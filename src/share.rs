use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::{Datelike, NaiveDate};

use crate::{
    life::DatePoint,
    model::{Family, Person, PersonId},
};

const HISTORICAL_AGE: u16 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShareMode {
    HistoricalNames,
    HideAll,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShareBranch {
    WholeTree,
    Ancestors(PersonId),
    Descendants(PersonId),
}

impl ShareBranch {
    pub fn people(self, family: &Family) -> Option<HashSet<PersonId>> {
        match self {
            Self::WholeTree => None,
            Self::Ancestors(id) => Some(family.ancestors(id)),
            Self::Descendants(id) => Some(family.descendants(id)),
        }
    }
}
pub struct PrivateShare {
    family: Family,
}

impl PrivateShare {
    pub fn prepare(
        original: &Family,
        mode: ShareMode,
        branch: ShareBranch,
        hidden: &HashSet<PersonId>,
        today: NaiveDate,
    ) -> Result<Self, &'static str> {
        original.validate()?;
        let selection = branch.people(original);
        let included: Vec<_> = original
            .people
            .iter()
            .filter(|person| {
                selection
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&person.id))
            })
            .collect();
        if included.is_empty() {
            return Err("This branch has no people to export.");
        }

        let ids: HashMap<_, _> = included
            .iter()
            .enumerate()
            .map(|(index, person)| (person.id, index as PersonId + 1))
            .collect();
        let people = included
            .iter()
            .map(|person| {
                let id = ids[&person.id];
                let dates = if mode == ShareMode::HistoricalNames && !hidden.contains(&person.id) {
                    historical_dates(person, today)
                } else {
                    None
                };
                let (name, born, died) = match dates {
                    Some((born, died)) => (person.name.clone(), born, died),
                    None => (format!("Private person {id}"), String::new(), String::new()),
                };
                Person {
                    id,
                    name,
                    born,
                    died,
                    parents: person
                        .parents
                        .iter()
                        .filter_map(|parent| ids.get(parent).copied())
                        .collect(),
                    ..Person::default()
                }
            })
            .collect();
        let partnerships = original
            .partnerships
            .iter()
            .filter_map(|[a, b]| {
                let mut pair = [*ids.get(a)?, *ids.get(b)?];
                pair.sort_unstable();
                Some(pair)
            })
            .collect();
        Ok(Self {
            family: Family {
                people,
                partnerships,
                ..Family::default()
            },
        })
    }

    pub fn suggested_name(&self) -> &'static str {
        "Private family tree.ged"
    }

    #[cfg(test)]
    pub fn write(&self, path: &Path) -> Result<(), String> {
        self.write_when(path, || Ok(()))
    }

    pub(crate) fn write_when(
        &self,
        path: &Path,
        before_commit: impl FnOnce() -> std::io::Result<()>,
    ) -> Result<(), String> {
        crate::gedcom::write_when(&self.family, path, before_commit)
    }
}

pub struct HistoricalName {
    pub id: PersonId,
    pub name: String,
    pub years: String,
}

pub fn historical_names(family: &Family, today: NaiveDate) -> Vec<HistoricalName> {
    let mut names: Vec<_> = family
        .people
        .iter()
        .filter_map(|person| {
            let (born, died) = historical_dates(person, today)?;
            let years = match (born.is_empty(), died.is_empty()) {
                (false, false) => format!("{born}–{died}"),
                (false, true) => format!("Born {born}"),
                (true, false) => format!("Died {died}"),
                (true, true) => String::new(),
            };
            Some(HistoricalName {
                id: person.id,
                name: person.name.clone(),
                years,
            })
        })
        .collect();
    names.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
    names
}
pub(crate) fn historical_dates(person: &Person, today: NaiveDate) -> Option<(String, String)> {
    let today = (
        u16::try_from(today.year()).ok()?,
        today.month() as u8,
        today.day() as u8,
    );
    let birth = privacy_date(&person.born);
    let death = privacy_date(&person.died);
    if birth.is_some_and(|birth| birth.start() > today)
        || death.is_some_and(|death| {
            death.start() > today || birth.is_some_and(|birth| death.end() < birth.start())
        })
    {
        return None;
    }
    let recorded_death = death.filter(|date| date.end() < today);
    let historical_birth = birth.is_some_and(|date| {
        let age_limit = today.0.saturating_sub(HISTORICAL_AGE);
        date.end() < (age_limit, today.1, today.2)
    });
    if recorded_death.is_none() && !historical_birth {
        return None;
    }
    let year = |date: Option<DatePoint>| {
        date.map(|date| date.start().0.to_string())
            .unwrap_or_default()
    };
    Some((year(birth), year(recorded_death)))
}

fn privacy_date(value: &str) -> Option<DatePoint> {
    let value = value.trim();
    let year = if value.contains('-') {
        value.split_once('-')?.0
    } else {
        value.split_whitespace().next_back()?
    };
    (year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| DatePoint::parse(value))
        .flatten()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::life::{EventKind, LifeEvent, RelationshipEvent, WebLink};
    use crate::model::{Citation, PersonDetails, SourceRecord};
    use crate::photo::Portrait;

    #[test]
    fn ambiguous_recent_and_inconsistent_dates_keep_people_private() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let dates = |born: &str, died: &str| {
            historical_dates(
                &Person {
                    born: born.into(),
                    died: died.into(),
                    ..Person::default()
                },
                today,
            )
        };
        for (born, died) in [
            ("", ""),
            ("1987", ""),
            ("86", ""),
            ("", "85"),
            ("1999", "before 2010"),
            ("1999", "not in 1990"),
            ("1999", "JANITOR 2010"),
            ("1999", "1970"),
            ("", "2026"),
            ("2026-12-06", ""),
            ("1906-12-05", ""),
            ("1906", ""),
            ("1980", "after 2024"),
        ] {
            assert_eq!(dates(born, died), None, "{born:?}, {died:?}");
        }
        assert_eq!(dates("1906-12-04", ""), Some(("1906".into(), "".into())));
        assert_eq!(dates("1900", ""), Some(("1900".into(), "".into())));
        assert_eq!(
            dates("2001", "4 DEC 2026"),
            Some(("2001".into(), "2026".into()))
        );
    }

    #[test]
    fn written_share_keeps_topology_and_drops_cross_record_identifiers() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let marker = "HIDDEN-RESEARCH-DETAIL";
        let photo = Portrait::from_image(image::DynamicImage::new_rgb8(50, 50)).unwrap();
        let mut original = Family {
            person_id_floor: 0,
            historical_places: Default::default(),
            people: vec![
                Person {
                    id: 501,
                    name: "Named Ancestor".into(),
                    born: "21 SEP 1820".into(),
                    died: "17 JAN 1891".into(),
                    place: marker.into(),
                    notes: format!("Grandchild: {marker}"),
                    details: PersonDetails {
                        sources: marker.into(),
                        occupation: marker.into(),
                        ..Default::default()
                    },
                    portrait: Some(photo),
                    citations: vec![Citation {
                        source: 43,
                        locator: marker.into(),
                        ..Default::default()
                    }],
                    ..Person::default()
                },
                Person {
                    id: 99,
                    name: "Recently Born".into(),
                    born: "1998-08-13".into(),
                    parents: vec![501],
                    ..Person::default()
                },
                Person {
                    id: 212,
                    name: "Dates Unknown".into(),
                    ..Person::default()
                },
                Person {
                    id: 23,
                    name: "Hide This Ancestor".into(),
                    born: "1800".into(),
                    ..Person::default()
                },
            ],
            partnerships: vec![[99, 212]],
            relationship_events: vec![RelationshipEvent {
                participants: vec![99, 212],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    note: marker.into(),
                    ..Default::default()
                },
            }],
            review_dismissals: Vec::new(),
            sources: vec![SourceRecord {
                id: 43,
                title: marker.into(),
                text: marker.into(),
                ..Default::default()
            }],
        };
        original.people[0].profile.tags.push(marker.into());
        original.people[0].profile.links.push(WebLink {
            title: marker.into(),
            url: "https://example.org/private".into(),
        });
        let eligible = historical_names(&original, today);
        assert_eq!(
            eligible.iter().map(|person| person.id).collect::<Vec<_>>(),
            [23, 501]
        );

        let share = PrivateShare::prepare(
            &original,
            ShareMode::HistoricalNames,
            ShareBranch::WholeTree,
            &HashSet::from([23]),
            today,
        )
        .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(share.suggested_name());
        share.write(&path).unwrap();
        let bytes = std::fs::read_to_string(&path).unwrap();
        for secret in [
            marker,
            "Recently Born",
            "Dates Unknown",
            "Hide This Ancestor",
            "@I501@",
            "@I99@",
            "@S43@",
            "1998",
            "SEP",
            "JAN",
            " MARR",
            " OBJE",
            " SOUR @",
            "example.org",
        ] {
            assert!(
                !bytes.contains(secret),
                "unexpected data in export: {secret}"
            );
        }
        let restored = crate::gedcom::read(&path).unwrap().family;
        assert_eq!(restored.people.len(), 4);
        assert_eq!(restored.people[0].name, "Named Ancestor");
        assert_eq!(restored.people[0].born, "1820");
        assert_eq!(restored.people[0].died, "1891");
        assert_eq!(restored.people[1].parents, [1]);
        assert_eq!(restored.partnerships, [[2, 3]]);
        assert_eq!(restored.people[3].name, "Private person 4");

        let topology = PrivateShare::prepare(
            &original,
            ShareMode::HideAll,
            ShareBranch::WholeTree,
            &HashSet::new(),
            today,
        )
        .unwrap();
        let path = directory.path().join("Topology.ged");
        topology.write(&path).unwrap();
        let restored = crate::gedcom::read(&path).unwrap().family;
        assert!(
            restored
                .people
                .iter()
                .all(|person| person.name.starts_with("Private person ")
                    && person.born.is_empty()
                    && person.died.is_empty())
        );
        for (index, branch) in [ShareBranch::Ancestors(99), ShareBranch::Descendants(501)]
            .into_iter()
            .enumerate()
        {
            let branch = PrivateShare::prepare(
                &original,
                ShareMode::HistoricalNames,
                branch,
                &HashSet::new(),
                today,
            )
            .unwrap();
            let path = directory.path().join(format!("Private branch {index}.ged"));
            branch.write(&path).unwrap();
            let reimported = crate::gedcom::read(&path).unwrap().family;
            assert_eq!(reimported.people.len(), 2);
            assert!(reimported.partnerships.is_empty());
            assert_eq!(reimported.people[1].parents, [1]);
        }
        let branch = PrivateShare::prepare(
            &original,
            ShareMode::HideAll,
            ShareBranch::Descendants(99),
            &HashSet::new(),
            today,
        )
        .unwrap();
        assert_eq!(branch.family.people.len(), 1);
        assert!(branch.family.people[0].parents.is_empty());
        assert_eq!(original.people[1].name, "Recently Born");
        assert!(original.people[0].portrait.is_some());
        assert_eq!(original.relationship_events.len(), 1);
    }
}
