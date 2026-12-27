//! The model tracker: which AI models are out, which are rumoured, and how solid a rumour is.
use crate::{AppError, WireTimestamp, https_url, model::text_enum};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Every released model, by maker and by provider. See https://models.dev.
pub const MODELS_URL: &str = "https://models.dev/catalog.json";
/// `data/rumours.json` as it is on this repository's main branch.
pub const RUMOURS_URL: &str =
    "https://raw.githubusercontent.com/diffwire/diffwire/main/data/rumours.json";

/// How long the tracker lists a released model.
const RELEASED_MONTHS: i64 = 12;
/// A rumour that nobody has looked at for longer than this may be out of date.
const STALE_DAYS: i64 = 14;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Lab {
    pub id: String,
    pub name: String,
    pub owner: Option<String>,
}

impl Lab {
    pub fn bundled() -> Result<Vec<Self>, AppError> {
        #[derive(Deserialize)]
        struct File {
            labs: Vec<Lab>,
        }
        toml::from_str::<File>(include_str!("../assets/labs.toml"))
            .map(|file| file.labs)
            .map_err(|error| AppError::Format(error.to_string()))
    }

    /// The name that models.dev gives the lab as the maker of a model.
    pub fn owner(&self) -> &str {
        self.owner.as_deref().unwrap_or(&self.id)
    }
}

/// A model that its lab offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct ReleasedModel {
    pub lab: String,
    pub name: String,
    #[specta(type = String)]
    pub released: Date,
    /// How many tokens it can read.
    pub context: Option<u32>,
    /// US dollars per million tokens.
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub open_weights: bool,
    /// Still being tried out, such as a beta.
    pub preview: bool,
    pub retired: bool,
}

text_enum! {
    EvidenceKind {
        // The lab, or someone who speaks for it, says so in public.
        Official => "official",
        // The name was seen in the lab's own product, documentation or code.
        Sighting => "sighting",
        // A publication reports it from sources of its own.
        Report => "report",
        // Anything else that someone says.
        Claim => "claim",
        // The lab, or someone who speaks for it, contradicts it.
        Denial => "denial",
    }
}

/// One origin of a rumour. Repeats of the same origin are left out of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Evidence {
    pub kind: EvidenceKind,
    /// Who said or found it.
    pub who: String,
    pub text: String,
    #[specta(type = String)]
    pub date: Date,
    pub url: String,
}

/// When someone said that a model is coming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Expected {
    pub text: String,
    pub who: String,
    /// The last day that fits what was said, if it named one.
    #[specta(type = Option<String>)]
    pub by: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Rumour {
    pub id: String,
    pub lab: String,
    pub name: String,
    pub summary: String,
    pub expected: Option<Expected>,
    /// When someone last looked for news about it.
    #[specta(type = String)]
    pub checked: Date,
    pub evidence: Vec<Evidence>,
}

text_enum! {
    RumourRating {
        Confirmed => "confirmed",
        Strong => "strong",
        Likely => "likely",
        Weak => "weak",
    }
}

impl Rumour {
    pub fn rating(&self) -> RumourRating {
        let count = |kind| {
            self.evidence
                .iter()
                .filter(|item| item.kind == kind)
                .count()
        };
        if count(EvidenceKind::Official) > 0 {
            RumourRating::Confirmed
        } else if count(EvidenceKind::Sighting) > 0 {
            RumourRating::Strong
        } else if count(EvidenceKind::Report) > 1 {
            RumourRating::Likely
        } else {
            RumourRating::Weak
        }
    }

    /// Whether the app can show it.
    pub fn is_valid(&self) -> bool {
        let nonempty = |text: &str| !text.trim().is_empty();
        let mut links = HashSet::new();
        nonempty(&self.id)
            && nonempty(&self.lab)
            && nonempty(&self.name)
            && nonempty(&self.summary)
            && self
                .expected
                .as_ref()
                .is_none_or(|expected| nonempty(&expected.text) && nonempty(&expected.who))
            && !self.evidence.is_empty()
            && self.evidence.iter().all(|item| {
                nonempty(&item.who)
                    && nonempty(&item.text)
                    && https_url(&item.url).is_ok()
                    && links.insert(item.url.as_str())
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct RatedRumour {
    #[serde(flatten)]
    pub rumour: Rumour,
    pub rating: RumourRating,
    /// The time it was expected by has passed.
    pub overdue: bool,
    pub stale: bool,
}

/// What the tracker shows.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ModelTracker {
    pub labs: Vec<Lab>,
    /// The most solid first, then the one with the latest news.
    pub rumours: Vec<RatedRumour>,
    /// The newest first.
    pub released: Vec<ReleasedModel>,
    pub rumour_check: ListCheck,
    pub released_check: ListCheck,
}

/// How recent one of the tracker's lists is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, specta::Type)]
pub struct ListCheck {
    /// When the list was last known to be up to date.
    pub updated: Option<WireTimestamp>,
    /// Why the last check failed, if it did.
    pub error: Option<String>,
}

/// The part of a name that tells models apart: "GLM-5.5" and "glm 5.5" are one model, while
/// "Gemini 4 Neon" and "Gemini 4 Neon 2" are not.
pub fn model_key(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

impl ModelTracker {
    pub fn new(
        labs: Vec<Lab>,
        rumours: Vec<Rumour>,
        mut released: Vec<ReleasedModel>,
        today: Date,
    ) -> Self {
        let out: HashSet<_> = released
            .iter()
            .map(|model| (model.lab.as_str(), model_key(&model.name)))
            .collect();
        let stale_before = today.saturating_sub(STALE_DAYS.days());
        let mut rumours: Vec<_> = rumours
            .into_iter()
            .filter(|rumour| !out.contains(&(rumour.lab.as_str(), model_key(&rumour.name))))
            .map(|rumour| RatedRumour {
                rating: rumour.rating(),
                overdue: (rumour.expected.as_ref())
                    .and_then(|expected| expected.by)
                    .is_some_and(|by| by < today),
                stale: rumour.checked < stale_before,
                rumour,
            })
            .collect();
        let latest = |rated: &RatedRumour| rated.rumour.evidence.iter().map(|item| item.date).max();
        rumours.sort_by_key(|rated| (rated.rating as u8, std::cmp::Reverse(latest(rated))));
        let since = today.saturating_sub(RELEASED_MONTHS.months());
        released.retain(|model| model.released >= since);
        released.sort_by(|a, b| (b.released.cmp(&a.released)).then_with(|| a.name.cmp(&b.name)));
        Self {
            labs,
            rumours,
            released,
            rumour_check: ListCheck::default(),
            released_check: ListCheck::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn evidence(kind: EvidenceKind) -> Evidence {
        Evidence {
            kind,
            who: "Someone".into(),
            text: "Says so".into(),
            date: date(2026, 12, 1),
            url: "https://example.org/".into(),
        }
    }
    fn rumour(name: &str, kinds: &[EvidenceKind]) -> Rumour {
        Rumour {
            id: model_key(name),
            lab: "acme".into(),
            name: name.into(),
            summary: "A model".into(),
            expected: None,
            checked: date(2026, 12, 20),
            evidence: kinds.iter().map(|kind| evidence(*kind)).collect(),
        }
    }
    fn released(name: &str, released: Date) -> ReleasedModel {
        ReleasedModel {
            lab: "acme".into(),
            name: name.into(),
            released,
            context: None,
            input_price: None,
            output_price: None,
            open_weights: false,
            preview: false,
            retired: false,
        }
    }
    const TODAY: Date = date(2026, 12, 27);

    #[test]
    fn the_best_evidence_sets_the_rating_and_the_order() {
        use EvidenceKind::*;
        let rumours = vec![
            rumour("Weak claims", &[Claim, Claim, Claim]),
            rumour("Weak report", &[Report, Denial]),
            rumour("Likely", &[Report, Report]),
            rumour("Confirmed", &[Claim, Official]),
            rumour("Strong", &[Sighting]),
        ];
        let tracker = ModelTracker::new(Vec::new(), rumours, Vec::new(), TODAY);
        let rated: Vec<_> = (tracker.rumours.iter())
            .map(|rated| (rated.rumour.name.as_str(), rated.rating))
            .collect();
        assert_eq!(
            rated,
            [
                ("Confirmed", RumourRating::Confirmed),
                ("Strong", RumourRating::Strong),
                ("Likely", RumourRating::Likely),
                ("Weak claims", RumourRating::Weak),
                ("Weak report", RumourRating::Weak),
            ]
        );
    }

    #[test]
    fn only_a_release_with_the_same_name_from_the_same_lab_settles_a_rumour() {
        let rumours = || {
            vec![
                rumour("Neon 2", &[EvidenceKind::Claim]),
                rumour("Flash-5.5", &[EvidenceKind::Claim]),
            ]
        };
        let names = |released| {
            ModelTracker::new(Vec::new(), rumours(), released, TODAY)
                .rumours
                .into_iter()
                .map(|rated| rated.rumour.name)
                .collect::<Vec<_>>()
        };
        let day = date(2026, 12, 26);
        assert_eq!(names(vec![released("Neon", day)]).len(), 2);
        assert_eq!(names(vec![released("Flash 55", day)]).len(), 2);
        assert_eq!(names(vec![released("flash 5.5", day)]), ["Neon 2"]);
        let elsewhere = ReleasedModel {
            lab: "other".into(),
            ..released("Neon 2", day)
        };
        assert_eq!(names(vec![elsewhere]).len(), 2);
    }

    #[test]
    fn a_rumour_is_overdue_or_stale_only_once_its_time_has_passed() {
        let with = |by, checked| {
            let mut rumour = rumour("Neon 2", &[EvidenceKind::Claim]);
            rumour.checked = checked;
            rumour.expected = Some(Expected {
                text: "Soon".into(),
                who: "Someone".into(),
                by,
            });
            let tracker = ModelTracker::new(Vec::new(), vec![rumour], Vec::new(), TODAY);
            (tracker.rumours[0].overdue, tracker.rumours[0].stale)
        };
        assert_eq!(with(Some(TODAY), date(2026, 12, 13)), (false, false));
        assert_eq!(with(Some(date(2026, 12, 26)), TODAY), (true, false));
        assert_eq!(with(None, date(2026, 12, 12)), (false, true));
    }

    #[test]
    fn released_models_are_listed_for_a_year_newest_first() {
        let models = vec![
            released("Old", date(2025, 12, 26)),
            released("Year", date(2025, 12, 27)),
            released("New B", date(2026, 12, 1)),
            released("New A", date(2026, 12, 1)),
        ];
        let tracker = ModelTracker::new(Vec::new(), Vec::new(), models, TODAY);
        let names: Vec<_> = tracker.released.iter().map(|model| &model.name).collect();
        assert_eq!(names, ["New A", "New B", "Year"]);
    }

    /// The checks an edit to the published file must pass. The app skips an entry that fails.
    #[test]
    fn the_published_rumours_are_complete() {
        #[derive(Deserialize)]
        struct File {
            rumours: Vec<Rumour>,
        }
        let file: File = serde_json::from_str(include_str!("../../../data/rumours.json")).unwrap();
        let labs: HashSet<_> = Lab::bundled()
            .unwrap()
            .into_iter()
            .map(|lab| lab.id)
            .collect();
        let (mut ids, mut names) = (HashSet::new(), HashSet::new());
        for rumour in &file.rumours {
            assert!(rumour.is_valid(), "{} lacks text or evidence", rumour.id);
            assert!(labs.contains(&rumour.lab), "{}: unknown lab", rumour.id);
            assert!(ids.insert(&rumour.id), "{} is listed twice", rumour.id);
            let name = (&rumour.lab, model_key(&rumour.name));
            assert!(names.insert(name), "{} is listed twice", rumour.name);
            let mut links = HashSet::new();
            for item in &rumour.evidence {
                assert!(links.insert(&item.url), "{}: repeated link", rumour.id);
                assert!(
                    item.date <= rumour.checked,
                    "{}: evidence is newer than the check",
                    rumour.id
                );
            }
        }
    }
}
