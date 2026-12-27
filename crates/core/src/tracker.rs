//! The model tracker: which AI models are out, which are rumoured, and how solid a rumour is.
use crate::{AppError, ModelNotifications, WireTimestamp, https_url, model::text_enum};
use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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
pub struct ModelListing {
    pub lab: String,
    pub name: String,
    #[specta(type = String)]
    pub released: Date,
    pub open_weights: bool,
    /// Still being tried out, such as a beta.
    pub preview: bool,
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ReleasedModel {
    #[serde(flatten)]
    pub model: ModelListing,
    pub key: String,
    pub stories: Vec<ModelStory>,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ModelStory {
    #[serde(flatten)]
    pub rumour: Rumour,
    pub rating: Option<RumourRating>,
    pub days_to_release: Option<i32>,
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
    /// The actual name, if it shipped under another one.
    pub released_as: Option<String>,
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
    /// Prefer the stated release name when both names appear in the catalogue.
    pub fn release_keys(&self) -> impl Iterator<Item = (String, String)> {
        self.released_as
            .iter()
            .chain([&self.name])
            .map(|name| (self.lab.clone(), model_key(name)))
    }

    pub fn rating(&self) -> RumourRating {
        Self::rate(self.evidence.iter())
    }

    fn rate<'a>(evidence: impl Iterator<Item = &'a Evidence> + Clone) -> RumourRating {
        let count = |kind| evidence.clone().filter(|item| item.kind == kind).count();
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
            && !model_key(&self.name).is_empty()
            && self
                .released_as
                .as_deref()
                .is_none_or(|name| !model_key(name).is_empty())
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
    pub key: String,
    pub rating: RumourRating,
    /// The time it was expected by has passed.
    pub overdue: bool,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct LabRhythm {
    #[specta(type = String)]
    pub last_release: Date,
    pub gaps: Option<ReleaseGaps>,
}

/// The middle half of historical gaps in days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ReleaseGaps {
    pub count: u32,
    pub low: i32,
    pub high: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ModelWatch {
    pub lab: String,
    /// None watches the whole lab.
    pub key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ModelChange {
    /// Increasing insertion id. Pass the newest visible id when marking changes seen.
    pub id: String,
    pub at: WireTimestamp,
    pub lab: String,
    pub key: String,
    pub name: String,
    pub seen: bool,
    #[serde(flatten)]
    pub change: ModelChangeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelChangeKind {
    NewRumour,
    RatingChanged {
        from: RumourRating,
        to: RumourRating,
    },
    TimingChanged {
        from: Option<Expected>,
        to: Option<Expected>,
    },
    NewDenial {
        evidence: Evidence,
    },
    Released {
        rumour_ids: Vec<String>,
    },
}

/// What the tracker shows.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ModelTracker {
    pub labs: Vec<Lab>,
    /// The most solid first, then the one with the latest news.
    pub rumours: Vec<RatedRumour>,
    /// The newest first.
    pub released: Vec<ReleasedModel>,
    /// By lab id, for labs with at least one dated release.
    pub rhythms: BTreeMap<String, LabRhythm>,
    /// Newest first.
    pub changes: Vec<ModelChange>,
    pub watches: Vec<ModelWatch>,
    pub model_notifications: ModelNotifications,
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

/// Join the complete lists before applying any display cutoff. Both the log and the
/// window use this match, even when the lab shipped under a different name.
pub fn settle_rumours(
    rumours: Vec<Rumour>,
    models: Vec<ModelListing>,
) -> (Vec<Rumour>, Vec<ReleasedModel>) {
    let mut index = HashMap::new();
    let mut released: Vec<_> = models
        .into_iter()
        .enumerate()
        .map(|(i, model)| {
            let key = model_key(&model.name);
            index.insert((model.lab.clone(), key.clone()), i);
            ReleasedModel {
                model,
                key,
                stories: Vec::new(),
            }
        })
        .collect();
    let mut pending = Vec::new();
    for rumour in rumours {
        let found = rumour.release_keys().find_map(|key| index.get(&key));
        let Some(&i) = found else {
            pending.push(rumour);
            continue;
        };
        let release = &mut released[i];
        let days_to_release = rumour
            .evidence
            .iter()
            .map(|item| item.date)
            .min()
            .filter(|first| *first < release.model.released)
            .map(|first| (release.model.released - first).get_days());
        let prior = rumour
            .evidence
            .iter()
            .filter(|item| item.date < release.model.released);
        let rating = days_to_release.map(|_| Rumour::rate(prior));
        release.stories.push(ModelStory {
            rating,
            rumour,
            days_to_release,
        });
    }
    (pending, released)
}

fn rhythms(models: &[ModelListing], today: Date) -> BTreeMap<String, LabRhythm> {
    let mut labs = BTreeMap::<_, BTreeSet<_>>::new();
    for model in models.iter().filter(|model| model.released <= today) {
        labs.entry(model.lab.clone())
            .or_default()
            .insert(model.released);
    }
    let since = today.saturating_sub(24.months());
    let recent = today.saturating_sub(RELEASED_MONTHS.months());
    labs.into_iter()
        .filter_map(|(lab, days)| {
            let last_release = *days.last()?;
            let days: Vec<_> = days.range(since..).copied().collect();
            let gaps = (days.len() >= 9 && days[days.len() - 4] >= recent).then(|| {
                let mut gaps: Vec<_> = days
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).get_days())
                    .collect();
                gaps.sort_unstable();
                // Inclusive quartiles: interpolate at p * (n - 1), then round outwards.
                let quartile = |q: usize| {
                    let rank = q * (gaps.len() - 1);
                    let (i, fraction) = (rank / 4, (rank % 4) as i32);
                    gaps[i] * (4 - fraction) + gaps[i + 1] * fraction
                };
                ReleaseGaps {
                    count: gaps.len() as u32,
                    low: quartile(1) / 4,
                    high: (quartile(3) + 3) / 4,
                }
            });
            Some((lab, LabRhythm { last_release, gaps }))
        })
        .collect()
}

impl ModelTracker {
    pub fn new(
        labs: Vec<Lab>,
        rumours: Vec<Rumour>,
        models: Vec<ModelListing>,
        today: Date,
    ) -> Self {
        let rhythms = rhythms(&models, today);
        let (rumours, mut released) = settle_rumours(rumours, models);
        let stale_before = today.saturating_sub(STALE_DAYS.days());
        let mut rumours: Vec<_> = rumours
            .into_iter()
            .map(|rumour| RatedRumour {
                key: model_key(&rumour.name),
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
        released.retain(|item| item.model.released >= since);
        released.sort_by(|a, b| {
            b.model
                .released
                .cmp(&a.model.released)
                .then_with(|| a.model.name.cmp(&b.model.name))
        });
        Self {
            labs,
            rumours,
            released,
            rhythms,
            changes: Vec::new(),
            watches: Vec::new(),
            model_notifications: ModelNotifications::default(),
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
            released_as: None,
            lab: "acme".into(),
            name: name.into(),
            summary: "A model".into(),
            expected: None,
            checked: date(2026, 12, 20),
            evidence: kinds.iter().map(|kind| evidence(*kind)).collect(),
        }
    }
    fn released(name: &str, released: Date) -> ModelListing {
        ModelListing {
            lab: "acme".into(),
            name: name.into(),
            released,
            open_weights: false,
            preview: false,
            retired: false,
        }
    }
    const TODAY: Date = date(2026, 12, 27);

    #[test]
    fn the_window_gets_each_story_under_the_name_that_shipped() {
        let mut early = serde_json::to_value(rumour("Secret", &[EvidenceKind::Claim])).unwrap();
        early["released_as"] = "FLASH-5.5".into();
        let tracker = ModelTracker::new(
            vec![],
            vec![
                serde_json::from_value(early).unwrap(),
                rumour("Flash 5.5", &[EvidenceKind::Official]),
            ],
            vec![released("Flash 5.5", TODAY)],
            TODAY,
        );
        assert!(tracker.rumours.is_empty());
        let wire = serde_json::to_value(tracker).unwrap();
        let stories = wire["released"][0]["stories"].as_array().unwrap();
        assert_eq!(stories.len(), 2);
        assert_eq!(stories[0]["days_to_release"], 26);
        assert_eq!(stories[0]["summary"], "A model");
    }

    #[test]
    fn the_last_release_can_be_older_than_the_display_window() {
        let tracker = ModelTracker::new(
            vec![],
            vec![],
            vec![
                released("Old", date(2024, 1, 1)),
                released("Future", date(2027, 1, 1)),
            ],
            TODAY,
        );
        let wire = serde_json::to_value(tracker).unwrap();
        assert_eq!(wire["rhythms"]["acme"]["last_release"], "2024-01-01");
        assert!(wire["rhythms"]["acme"]["gaps"].is_null());
    }

    #[test]
    fn a_story_keeps_the_first_evidence_and_the_stated_timing() {
        let mut item = rumour("Early", &[EvidenceKind::Claim, EvidenceKind::Report]);
        item.evidence[1].date = date(2026, 11, 1);
        item.expected = Some(Expected {
            text: "Soon".into(),
            who: "Jo".into(),
            by: None,
        });
        let release = |date| {
            let tracker = ModelTracker::new(
                vec![],
                vec![item.clone()],
                vec![released("Early", date)],
                TODAY,
            );
            tracker.released[0].stories[0].clone()
        };
        assert_eq!(release(TODAY).rumour, item);
        assert_eq!(release(TODAY).days_to_release, Some(56));
        assert_eq!(release(date(2026, 11, 1)).days_to_release, None);
        assert_eq!(release(date(2026, 10, 31)).days_to_release, None);
    }

    #[test]
    fn an_old_release_still_settles_a_rumour_and_an_alias_is_lab_specific() {
        let mut item = rumour("Early", &[EvidenceKind::Claim]);
        item.released_as = Some("Final".into());
        let mut model = released("Final", date(2024, 12, 27));
        let tracker = ModelTracker::new(vec![], vec![item.clone()], vec![model.clone()], TODAY);
        assert!(tracker.rumours.is_empty() && tracker.released.is_empty());
        model.lab = "elsewhere".into();
        let tracker = ModelTracker::new(
            vec![],
            vec![item.clone()],
            vec![model, released("Early", TODAY)],
            TODAY,
        );
        assert_eq!(tracker.released[0].stories[0].rumour, item);
        item.released_as = Some("   ".into());
        assert!(!item.is_valid());
    }

    #[test]
    fn rhythm_uses_distinct_days_in_two_inclusive_windows_per_lab() {
        // Gaps are 1, 3, 6, 9, 346, 11, 16, 30. Quartiles are 5.25 and 19.5.
        let start = date(2024, 12, 27);
        let mut models: Vec<_> = [0, 1, 4, 10, 19, 365, 376, 392, 422]
            .into_iter()
            .map(|offset| released(&format!("Version {offset}"), start + offset.days()))
            .collect();
        models.push(released("Variant", start));
        models.push(released("Too early", start - 1.day()));
        models.push(released("Future", TODAY + 1.day()));
        models.push(ModelListing {
            lab: "other".into(),
            ..released("Other", TODAY)
        });
        models.reverse();
        let tracker = ModelTracker::new(vec![], vec![], models.clone(), TODAY);
        assert_eq!(
            tracker.rhythms["acme"].gaps,
            Some(ReleaseGaps {
                count: 8,
                low: 5,
                high: 20
            })
        );
        assert_eq!(tracker.rhythms["acme"].last_release, start + 422.days());
        assert!(tracker.rhythms["other"].gaps.is_none());
        assert_eq!(
            tracker
                .released
                .iter()
                .filter(|item| item.model.lab == "acme" && item.model.released <= TODAY)
                .count(),
            4
        );
        models.retain(|model| model.released != start + 1.day());
        assert!(rhythms(&models, TODAY)["acme"].gaps.is_none());
        models.push(released("Extra", start + 2.days()));
        models.push(released("Another", start + 3.days()));
        assert!(rhythms(&models, TODAY + 1.day())["acme"].gaps.is_some());
        models.retain(|model| model.name != "Future");
        assert!(rhythms(&models, TODAY + 1.day())["acme"].gaps.is_none());
    }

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
        let elsewhere = ModelListing {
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
        let names: Vec<_> = tracker
            .released
            .iter()
            .map(|item| &item.model.name)
            .collect();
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
