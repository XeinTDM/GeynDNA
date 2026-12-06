use std::collections::{HashMap, HashSet};

use crate::{
    life::DatePoint,
    merge::{MergeChoices, MergeReport, ProfileMerge},
    model::{Family, Person, PersonId, RelativeKind},
    person_search::search_key,
    relationships::{LinkChange, ParentKind},
    research_evidence::ResearchEvidence,
};

#[derive(Clone, Copy)]
pub struct ImportMatch {
    pub existing: PersonId,
    pub incoming: PersonId,
}

pub struct SuggestedMatch {
    pub pair: ImportMatch,
    pub reason: &'static str,
    pub ambiguous: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum MatchKey {
    ExactBirthday((u16, u8, u8)),
    BirthYear(u16),
    Birthplace(String),
}

struct MatchProfile {
    id: PersonId,
    names: Vec<String>,
    birth: Option<DatePoint>,
    death: Option<DatePoint>,
    birthplace: String,
}

impl MatchProfile {
    fn new(person: &Person) -> Self {
        let mut names: Vec<_> = std::iter::once(person.name.as_str())
            .chain(person.searchable_names().map(|(name, _)| name))
            .map(search_key)
            .filter(|name| name.split_whitespace().count() > 1 && !name.starts_with("unknown "))
            .collect();
        names.sort_unstable();
        names.dedup();
        Self {
            id: person.id,
            names,
            birth: DatePoint::parse(&person.born),
            death: DatePoint::parse(&person.died),
            birthplace: search_key(&person.place),
        }
    }

    fn keys(&self) -> impl Iterator<Item = (MatchKey, &str)> {
        self.birth
            .filter(|birth| birth.start() == birth.end())
            .map(|birth| MatchKey::ExactBirthday(birth.start()))
            .into_iter()
            .chain(self.birth.map(|birth| MatchKey::BirthYear(birth.start().0)))
            .chain(
                (!self.birthplace.is_empty())
                    .then(|| MatchKey::Birthplace(self.birthplace.clone())),
            )
            .flat_map(move |key| {
                self.names
                    .iter()
                    .map(move |name| (key.clone(), name.as_str()))
            })
    }

    fn evidence(&self, other: &Self) -> Option<(u8, &'static str)> {
        let overlaps = |first: DatePoint, second: DatePoint| {
            first.start() <= second.end() && second.start() <= first.end()
        };
        let birth = self.birth.zip(other.birth);
        if birth.is_some_and(|(first, second)| !overlaps(first, second))
            || self
                .death
                .zip(other.death)
                .is_some_and(|(first, second)| !overlaps(first, second))
        {
            return None;
        }
        let birthplace = !self.birthplace.is_empty() && self.birthplace == other.birthplace;
        let exact_birthday =
            birth.is_some_and(|(first, second)| first == second && first.start() == first.end());
        Some(match (exact_birthday, birth.is_some(), birthplace) {
            (true, _, true) => (0, "Same name, birth date, and birthplace"),
            (true, _, false) => (1, "Same name and exact birth date"),
            (false, true, true) => (2, "Same name, birth year, and birthplace"),
            (false, true, false) => (3, "Same name and birth year"),
            (false, false, true) => (4, "Same name and birthplace"),
            _ => return None,
        })
    }
}

pub fn suggest_import_matches(current: &Family, incoming: &Family) -> Vec<SuggestedMatch> {
    const COMMON_BUCKET: usize = 32;
    let profiles: Vec<_> = current.people.iter().map(MatchProfile::new).collect();
    let mut index = HashMap::<(MatchKey, &str), Vec<&MatchProfile>>::new();
    for profile in &profiles {
        for key in profile.keys() {
            index.entry(key).or_default().push(profile);
        }
    }
    let mut suggestions = Vec::new();
    let mut existing_counts = HashMap::<PersonId, usize>::new();
    let mut incoming_counts = HashMap::<PersonId, usize>::new();
    for person in &incoming.people {
        let imported = MatchProfile::new(person);
        let mut seen = HashSet::new();
        for key in imported.keys() {
            let Some(bucket) = index
                .get(&key)
                .filter(|bucket| bucket.len() <= COMMON_BUCKET)
            else {
                continue;
            };
            for existing in bucket {
                if seen.insert(existing.id)
                    && let Some((rank, reason)) = existing.evidence(&imported)
                {
                    *existing_counts.entry(existing.id).or_default() += 1;
                    *incoming_counts.entry(imported.id).or_default() += 1;
                    suggestions.push((
                        rank,
                        SuggestedMatch {
                            pair: ImportMatch {
                                existing: existing.id,
                                incoming: imported.id,
                            },
                            reason,
                            ambiguous: false,
                        },
                    ));
                }
            }
        }
    }
    for (_, suggestion) in &mut suggestions {
        suggestion.ambiguous = existing_counts[&suggestion.pair.existing] > 1
            || incoming_counts[&suggestion.pair.incoming] > 1;
    }
    suggestions.sort_by_key(|(rank, candidate)| {
        (
            candidate.ambiguous,
            *rank,
            candidate.pair.incoming,
            candidate.pair.existing,
        )
    });
    suggestions
        .into_iter()
        .map(|(_, suggestion)| suggestion)
        .collect()
}

pub enum ImportConnection {
    Separate,
    Matches(Vec<ImportMatch>),
    Relative {
        existing: PersonId,
        incoming: PersonId,
        kind: RelativeKind,
        parent_kind: ParentKind,
    },
}

pub struct TreeImport {
    pub family: Family,
    pub focus: PersonId,
    pub added_people: usize,
    pub added_sources: usize,
    pub merge: Option<MergeReport>,
}

impl Family {
    pub fn preview_tree_import(
        &self,
        incoming: &Self,
        connection: ImportConnection,
    ) -> Result<TreeImport, &'static str> {
        incoming.validate()?;
        if incoming.people.is_empty() {
            return Err("The import has no people to add.");
        }
        let people_ids = allocate_ids(
            Some(self.person_id_high_watermark()),
            incoming.people.iter().map(|person| person.id),
            "The tree has run out of person IDs.",
        )?;
        let source_ids = allocate_ids(
            self.sources.iter().map(|source| source.id).max(),
            incoming.sources.iter().map(|source| source.id),
            "The tree has run out of source IDs.",
        )?;

        let mut incoming = incoming.clone();
        incoming.rekey_research_records()?;
        let first_imported = people_ids[&incoming.people[0].id];
        let mut family = self.clone();
        family.import_historical_places(&mut incoming)?;
        family
            .people
            .extend(incoming.people.into_iter().map(|mut person| {
                person.id = people_ids[&person.id];
                for parent in &mut person.parents {
                    *parent = people_ids[parent];
                }
                person.parent_types = person
                    .parent_types
                    .into_iter()
                    .map(|(id, kind)| (people_ids[&id], kind))
                    .collect();
                for citation in person.all_citations_mut() {
                    citation.source = source_ids[&citation.source];
                }
                for task in &mut person.profile.research {
                    task.update_evidence(|link| match link {
                        ResearchEvidence::Person(id) => {
                            people_ids.get(&id).copied().map(ResearchEvidence::Person)
                        }
                        _ => Some(link),
                    });
                }
                person
            }));
        family
            .sources
            .extend(incoming.sources.into_iter().map(|mut source| {
                source.id = source_ids[&source.id];
                source
            }));
        family
            .partnerships
            .extend(incoming.partnerships.iter().map(|pair| {
                let mut ids = pair.map(|id| people_ids[&id]);
                ids.sort_unstable();
                ids
            }));
        family
            .relationship_events
            .extend(incoming.relationship_events.into_iter().map(|mut record| {
                for person in &mut record.participants {
                    *person = people_ids[person];
                }
                record.participants.sort_unstable();
                for citation in &mut record.event.citations {
                    citation.source = source_ids[&citation.source];
                }
                record
            }));
        family
            .review_dismissals
            .extend(incoming.review_dismissals.iter().filter_map(|key| {
                let mut key = key.clone();
                key.person = *people_ids.get(&key.person)?;
                if let Some(related) = key.related {
                    key.related = Some(*people_ids.get(&related)?);
                }
                Some(key)
            }));

        let existing_ids: HashSet<_> = self.people.iter().map(|person| person.id).collect();
        let resolve = |existing, incoming| {
            if !existing_ids.contains(&existing) {
                return Err("Choose a person from the current tree.");
            }
            people_ids
                .get(&incoming)
                .copied()
                .ok_or("Choose a person from the imported tree.")
        };
        let mut merge = None;
        let focus;
        match connection {
            ImportConnection::Separate => {
                family.validate()?;
                focus = first_imported;
            }
            ImportConnection::Matches(matches) => {
                focus = matches
                    .first()
                    .ok_or("Add a profile match to review.")?
                    .existing;
                let merges: Vec<_> = matches
                    .into_iter()
                    .map(|pair| {
                        Ok(ProfileMerge {
                            keeper: pair.existing,
                            other: resolve(pair.existing, pair.incoming)?,
                            choices: MergeChoices::default(),
                        })
                    })
                    .collect::<Result<_, &'static str>>()?;
                let preview = family.preview_profile_merges(&merges)?;
                family = preview.family;
                merge = Some(preview.report);
            }
            ImportConnection::Relative {
                existing,
                incoming,
                kind,
                parent_kind,
            } => {
                let imported = resolve(existing, incoming)?;
                family =
                    family.with_link(existing, imported, kind, LinkChange::Attach(parent_kind))?;
                focus = existing;
            }
        }
        Ok(TreeImport {
            added_people: family.people.len().saturating_sub(self.people.len()),
            added_sources: source_ids.len(),
            focus,
            family,
            merge,
        })
    }
}

fn allocate_ids(
    highest: Option<u64>,
    incoming: impl Iterator<Item = u64>,
    exhausted: &'static str,
) -> Result<HashMap<u64, u64>, &'static str> {
    let mut next = highest.unwrap_or(0);
    incoming
        .map(|old| {
            next = next.checked_add(1).ok_or(exhausted)?;
            Ok((old, next))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_shared_recorded_names_and_marks_namesakes_for_review() {
        use crate::model::PersonDetails;

        let person = |id, name: &str, birth: &str, place: &str| Person {
            id,
            name: name.into(),
            born: birth.into(),
            place: place.into(),
            ..Person::default()
        };
        let mut current = Family {
            people: vec![
                person(1, "Éva Ward", "12 JAN 1901", "York, England"),
                person(2, "Eva Miles", "12 JAN 1901", "Bristol"),
                person(3, "Oliver Grant", "", "York, England"),
                person(4, "Robin Hart", "", ""),
            ],
            ..Family::default()
        };
        for profile in &mut current.people[..2] {
            profile.details = PersonDetails {
                birth_name: "Éva Lind".into(),
                ..PersonDetails::default()
            };
        }
        let incoming = Family {
            people: vec![
                person(21, "Eva /Lind/", "1901-01-12", "York England"),
                person(22, "Oliver Grant", "", "York England"),
                person(23, "Eva Lind", "12 FEB 1901", "York England"),
                person(24, "Robin Hart", "", ""),
            ],
            ..Family::default()
        };
        let suggestions = suggest_import_matches(&current, &incoming);
        let pairs = suggestions
            .iter()
            .map(|candidate| {
                (
                    candidate.pair.existing,
                    candidate.pair.incoming,
                    candidate.ambiguous,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(pairs, [(3, 22, false), (1, 21, true), (2, 21, true)]);
        assert_eq!(
            suggestions[1].reason,
            "Same name, birth date, and birthplace"
        );
        assert_eq!(suggestions[0].reason, "Same name and birthplace");

        let large_namesake_group = Family {
            people: (1..=40)
                .map(|id| {
                    person(
                        id,
                        "Eva Lind",
                        if id == 1 { "12 JAN 1901" } else { "1901" },
                        "",
                    )
                })
                .collect(),
            ..Family::default()
        };
        let precise = suggest_import_matches(&large_namesake_group, &incoming);
        assert_eq!(precise.len(), 1);
        assert_eq!(
            (precise[0].pair.existing, precise[0].pair.incoming),
            (1, 21)
        );
    }
    use crate::{
        life::{EventKind, LifeEvent, RelationshipEvent},
        model::{Citation, CitationScope, Person, SourceRecord},
        names::AlternateName,
    };

    fn trees() -> (Family, Family) {
        let person = |id, name: &str| Person {
            id,
            name: name.into(),
            ..Default::default()
        };
        let source = |title: &str| SourceRecord {
            id: 1,
            title: title.into(),
            ..Default::default()
        };
        let existing = Family {
            people: vec![Person {
                born: "1901".into(),
                ..person(1, "Eva Ward")
            }],
            sources: vec![source("Existing register")],
            ..Default::default()
        };
        let mut incoming = Family {
            people: vec![
                person(3, "Johan Ward"),
                person(1, "Eva Ward"),
                person(2, "Iris Ward"),
            ],
            sources: vec![source("Imported register")],
            partnerships: vec![[1, 3]],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 3],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1926".into(),
                    citations: vec![Citation {
                        source: 1,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            }],
            ..Default::default()
        };
        let eva = &mut incoming.people[1];
        eva.born = "1902".into();
        eva.citations.push(Citation {
            source: 1,
            scope: CitationScope::Birth,
            locator: "Page 3".into(),
            ..Default::default()
        });
        eva.profile.alternate_names.push(AlternateName {
            name: "Eva Holm".into(),
            citations: vec![Citation {
                source: 1,
                scope: CitationScope::Name,
                ..Default::default()
            }],
            ..Default::default()
        });
        let iris = &mut incoming.people[2];
        iris.parents = vec![1, 3];
        iris.set_parent_kind(1, ParentKind::Adoptive);
        (existing, incoming)
    }

    #[test]
    fn importing_a_matching_profile_reconnects_relationships_and_evidence() {
        let (existing, incoming) = trees();
        let preview = existing
            .preview_tree_import(
                &incoming,
                ImportConnection::Matches(vec![ImportMatch {
                    existing: 1,
                    incoming: 1,
                }]),
            )
            .unwrap();
        let family = preview.family;
        assert_eq!(preview.added_people, 2);
        assert_eq!(preview.added_sources, 1);
        assert_eq!(family.partnerships, [[1, 2]]);
        assert_eq!(family.relationship_events[0].participants, [1, 2]);
        assert_eq!(family.relationship_events[0].event.citations[0].source, 2);
        assert_eq!(family.get(4).unwrap().parents, [1, 2]);
        assert_eq!(family.get(4).unwrap().parent_kind(1), ParentKind::Adoptive);
        let eva = family.get(1).unwrap();
        assert_eq!(eva.born, "1901");
        let alternate = eva
            .profile
            .events
            .iter()
            .find(|event| !event.primary && event.kind == EventKind::Birth)
            .unwrap();
        assert_eq!(alternate.date, "1902");
        assert_eq!(alternate.citations[0].source, 2);
        assert_eq!(eva.profile.alternate_names[0].citations[0].source, 2);
        assert_eq!(family.source(2).unwrap().title, "Imported register");
        assert_eq!(incoming.sources[0].id, 1);
        family.validate().unwrap();
    }

    #[test]
    fn importing_a_relative_keeps_both_profiles_and_can_make_a_typed_link() {
        let (existing, incoming) = trees();
        let separate = existing
            .preview_tree_import(&incoming, ImportConnection::Separate)
            .unwrap();
        assert_eq!(separate.added_people, 3);
        assert!(separate.family.get(1).unwrap().parents.is_empty());
        assert_eq!(separate.family.partnerships, [[2, 3]]);
        let preview = existing
            .preview_tree_import(
                &incoming,
                ImportConnection::Relative {
                    existing: 1,
                    incoming: 2,
                    kind: RelativeKind::Child,
                    parent_kind: ParentKind::Foster,
                },
            )
            .unwrap();
        let matched = preview.family.get(4).unwrap();
        assert_eq!(matched.parents, [3, 2, 1]);
        assert_eq!(matched.parent_kind(1), ParentKind::Foster);
        assert_eq!(preview.added_people, 3);
        assert!(
            existing
                .preview_tree_import(
                    &incoming,
                    ImportConnection::Matches(vec![ImportMatch {
                        existing: 4,
                        incoming: 1
                    }])
                )
                .is_err()
        );
    }

    #[test]
    fn importing_multiple_matches_resolves_couples_and_parent_links_once() {
        let (mut existing, incoming) = trees();
        existing.people.push(Person {
            id: 2,
            name: "Johan Ward".into(),
            ..Default::default()
        });
        existing.partnerships.push([1, 2]);
        let preview = existing
            .preview_tree_import(
                &incoming,
                ImportConnection::Matches(vec![
                    ImportMatch {
                        existing: 1,
                        incoming: 1,
                    },
                    ImportMatch {
                        existing: 2,
                        incoming: 3,
                    },
                ]),
            )
            .unwrap();
        assert_eq!(preview.added_people, 1);
        assert_eq!(preview.family.partnerships, [[1, 2]]);
        assert_eq!(preview.family.relationship_events[0].participants, [1, 2]);
        assert_eq!(
            preview.family.relationship_events[0].event.citations[0].source,
            2
        );
        let iris = preview
            .family
            .people
            .iter()
            .find(|person| person.name == "Iris Ward")
            .unwrap();
        assert_eq!(iris.parents, [1, 2]);
        assert_eq!(iris.parent_kind(1), ParentKind::Adoptive);
        assert!(
            existing
                .preview_tree_import(
                    &incoming,
                    ImportConnection::Matches(vec![
                        ImportMatch {
                            existing: 1,
                            incoming: 1
                        },
                        ImportMatch {
                            existing: 2,
                            incoming: 1
                        },
                    ])
                )
                .is_err()
        );
    }

    #[test]
    fn import_rejects_matches_that_create_an_ancestry_cycle_together() {
        let (mut existing, mut incoming) = trees();
        existing.people.push(Person {
            id: 2,
            name: "Iris Ward".into(),
            ..Default::default()
        });
        existing.people[0].parents = vec![2];
        incoming.partnerships.clear();
        incoming.relationship_events.clear();
        let error = existing
            .preview_tree_import(
                &incoming,
                ImportConnection::Matches(vec![
                    ImportMatch {
                        existing: 1,
                        incoming: 1,
                    },
                    ImportMatch {
                        existing: 2,
                        incoming: 2,
                    },
                ]),
            )
            .err();
        assert_eq!(error, Some("A person cannot be their own ancestor."));
    }
}
