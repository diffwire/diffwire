//! Reads the two lists of the model tracker.

use crate::{Result, malformed};
use diffwire_core::{Lab, ModelListing, Rumour, model_key};
use jiff::civil::Date;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Catalog {
    providers: HashMap<String, Entry<Provider>>,
    /// Each model as its maker describes it, by `maker/model`.
    #[serde(default)]
    models: HashMap<String, Entry<Original>>,
}

/// One entry that cannot be read does not hide the others.
#[derive(Deserialize)]
#[serde(untagged)]
enum Entry<T> {
    Read(T),
    Unreadable(IgnoredAny),
}

impl<T> Entry<T> {
    fn read(self) -> Option<T> {
        match self {
            Entry::Read(entry) => Some(entry),
            Entry::Unreadable(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct Provider {
    models: HashMap<String, Entry<Model>>,
}

#[derive(Deserialize)]
struct Original {
    name: String,
    release_date: Date,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    name: String,
    release_date: Date,
    canonical_model_id: Option<String>,
    #[serde(default)]
    open_weights: bool,
    status: Option<String>,
}

impl Model {
    /// Labs also host each other's models, which are news only from their maker.
    fn is_by(&self, lab: &Lab) -> bool {
        let maker = self.canonical_model_id.as_deref().unwrap_or(&self.id);
        (maker.split_once('/')).is_none_or(|(maker, _)| maker == lab.owner())
    }

    /// Whether this name always means the newest version, which is listed as well.
    fn is_alias(&self) -> bool {
        [&self.name, &self.id]
            .iter()
            .any(|value| model_key(value).split(' ').any(|word| word == "latest"))
    }
}

/// The models that these labs made. An entry that cannot be read is left out, and so is one
/// without an exact date.
pub fn released(raw: &str, labs: &[Lab]) -> Result<Vec<ModelListing>> {
    let mut catalog: Catalog = serde_json::from_str(raw).map_err(malformed)?;
    // A provider dates a name by what it runs now, so the maker's own date comes first.
    let mut dates = HashMap::<_, Date>::new();
    for (id, original) in catalog.models {
        if let (Some((maker, _)), Some(original)) = (id.split_once('/'), original.read()) {
            dates
                .entry((maker.to_owned(), model_key(&original.name)))
                .and_modify(|date| *date = original.release_date.min(*date))
                .or_insert(original.release_date);
        }
    }
    let mut found = Vec::new();
    for lab in labs {
        let Some(provider) = catalog.providers.remove(&lab.id).and_then(Entry::read) else {
            continue;
        };
        let mut models: Vec<Model> = provider
            .models
            .into_values()
            .filter_map(Entry::read)
            .filter(|model| model.is_by(lab) && !model.is_alias())
            .collect();
        // Snapshots and regional copies share a name. The first one is the release.
        models.sort_by(|a, b| (a.release_date, &a.id).cmp(&(b.release_date, &b.id)));
        let mut names = HashSet::new();
        models.retain(|model| {
            let key = model_key(&model.name);
            !key.is_empty() && names.insert(key)
        });
        found.extend(models.into_iter().map(|model| {
            let original = dates.get(&(lab.owner().to_owned(), model_key(&model.name)));
            ModelListing {
                lab: lab.id.clone(),
                released: original.copied().unwrap_or(model.release_date),
                open_weights: model.open_weights,
                preview: matches!(model.status.as_deref(), Some("alpha" | "beta")),
                retired: model.status.as_deref() == Some("deprecated"),
                name: model.name,
            }
        }));
    }
    if found.is_empty() {
        return Err(malformed("no models found"));
    }
    Ok(found)
}

/// The rumours that this version of the app understands. A newer file may hold others.
pub fn rumours(raw: &str) -> Result<Vec<Rumour>> {
    #[derive(Deserialize)]
    struct File {
        rumours: Vec<Value>,
    }
    let file: File = serde_json::from_str(raw).map_err(malformed)?;
    let mut ids = HashSet::new();
    Ok(file
        .rumours
        .into_iter()
        .filter_map(|rumour| serde_json::from_value::<Rumour>(rumour).ok())
        .filter(|rumour| rumour.is_valid() && ids.insert(rumour.id.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_models_are_the_labs_own_without_copies() {
        let raw = include_str!("../../tests/fixtures/models-dev.json");
        let lab = |id: &str, owner: Option<&str>| Lab {
            id: id.into(),
            name: id.into(),
            owner: owner.map(Into::into),
        };
        let labs = [
            lab("acme", None),
            lab("orbit", Some("orbitai")),
            lab("gone", None),
        ];
        let mut models = released(raw, &labs).unwrap();
        models.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = models
            .iter()
            .map(|model| (model.lab.as_str(), model.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("acme", "Acme 2"),
                ("acme", "Acme 2 Mini"),
                ("acme", "Acme Voice"),
                ("orbit", "Orbit-5"),
            ]
        );
        let acme = &models[0];
        assert_eq!(acme.released, jiff::civil::date(2026, 11, 3));
        assert!(models[1].preview && models[2].retired);
        assert!(models[3].open_weights);
        assert!(released(r#"{"providers":{}}"#, &labs).is_err());
    }

    #[test]
    fn an_entry_from_a_newer_file_does_not_hide_the_others() {
        let raw = r#"{"rumours":[
            {"id":"a","lab":"acme","name":"Acme 3","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[{"kind":"claim","who":"W","text":"T","date":"2026-12-01","url":"https://example.org/"}]},
            {"id":"b","lab":"acme","name":"Acme 4","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[{"kind":"telepathy","who":"W","text":"T","date":"2026-12-01","url":"https://example.org/"}]},
            {"id":"c","lab":"acme","name":"Acme 5","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[{"kind":"claim","who":"W","text":"T","date":"2026-12-01","url":"http://example.org/"}]},
            {"id":"a","lab":"acme","name":"Duplicate ID","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[{"kind":"claim","who":"W","text":"T","date":"2026-12-01","url":"https://example.org/dup"}]},
            {"id":"d","lab":"acme","name":"Duplicate Link","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[
                {"kind":"claim","who":"W","text":"T","date":"2026-12-01","url":"https://example.org/same"},
                {"kind":"claim","who":"W2","text":"T2","date":"2026-12-01","url":"https://example.org/same"}
             ]},
            {"id":"e","lab":"acme","name":"Blank Evidence","summary":"S","expected":null,"checked":"2026-12-01",
             "evidence":[{"kind":"claim","who":" ","text":"T","date":"2026-12-01","url":"https://example.org/blank"}]}
        ]}"#;
        let names: Vec<_> = (rumours(raw).unwrap().into_iter())
            .map(|rumour| rumour.name)
            .collect();
        assert_eq!(names, ["Acme 3"]);
        assert!(rumours("<html>").is_err());
    }

    #[test]
    fn blank_names_and_latest_ids_are_ignored() {
        let raw = r#"{"providers":{"acme":{"models":{
            "blank":{"id":"blank","name":"  ","release_date":"2026-11-03"},
            "alias":{"id":"acme-latest","name":"Colour","release_date":"2026-11-04"},
            "named":{"id":"named","name":"Acme 1","release_date":"2026-11-03"}
        }}}}"#;
        let labs = [Lab {
            id: "acme".into(),
            name: "Acme".into(),
            owner: None,
        }];
        let models = released(raw, &labs).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "Acme 1");
    }
}
