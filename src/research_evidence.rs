use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    life::{EventKey, LifeEvent},
    model::{Citation, CitationTarget, Family, Person, PersonId},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchEvidence {
    Person(PersonId),
    Event(u64),
    Citation(u64),
}

// Timeline and citation editors use list positions. A research link stores an ID
// on the record itself so a changed list position cannot redirect the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceTarget {
    Person(PersonId),
    Event(PersonId, EventKey),
    Citation(CitationTarget, usize),
}

impl Family {
    pub fn link_research_evidence(
        &mut self,
        target: EvidenceTarget,
    ) -> Result<ResearchEvidence, &'static str> {
        let ids = match target {
            EvidenceTarget::Person(id) => {
                return self
                    .get(id)
                    .map(|_| ResearchEvidence::Person(id))
                    .ok_or("The linked person is no longer available.");
            }
            EvidenceTarget::Event(id, key) => &mut self.research_event_mut(id, key)?.research_ids,
            EvidenceTarget::Citation(target, index) => {
                &mut self
                    .target_citations_mut(target)?
                    .get_mut(index)
                    .ok_or("The linked citation is no longer available.")?
                    .research_ids
            }
        };
        if ids.is_empty() {
            ids.push(new_evidence_id()?);
        }
        Ok(match target {
            EvidenceTarget::Event(..) => ResearchEvidence::Event(ids[0]),
            EvidenceTarget::Citation(..) => ResearchEvidence::Citation(ids[0]),
            EvidenceTarget::Person(id) => ResearchEvidence::Person(id),
        })
    }

    fn research_event_mut(
        &mut self,
        id: PersonId,
        key: EventKey,
    ) -> Result<&mut LifeEvent, &'static str> {
        const MISSING: &str = "The linked timeline fact is no longer available.";
        if let EventKey::Relationship(index) = key {
            return self
                .relationship_events
                .get_mut(index)
                .filter(|record| record.participants.contains(&id))
                .map(|record| &mut record.event)
                .ok_or(MISSING);
        }
        let person = self
            .people
            .iter_mut()
            .find(|person| person.id == id)
            .ok_or(MISSING)?;
        match key {
            EventKey::Additional(index) => person
                .profile
                .events
                .get_mut(index)
                .filter(|event| !event.primary)
                .ok_or(MISSING),
            EventKey::Primary(kind) => {
                if !person.has_primary_event(kind) {
                    return Err(MISSING);
                }
                let events = &mut person.profile.events;
                let index = events
                    .iter()
                    .position(|event| event.primary && event.kind == kind)
                    .unwrap_or_else(|| {
                        events.push(LifeEvent {
                            kind,
                            primary: true,
                            ..LifeEvent::default()
                        });
                        events.len() - 1
                    });
                Ok(&mut events[index])
            }
            EventKey::Relationship(_) => unreachable!(),
        }
    }

    pub fn resolve_research_evidence(&self, link: ResearchEvidence) -> Option<EvidenceTarget> {
        match link {
            ResearchEvidence::Person(id) => self.get(id).map(|_| EvidenceTarget::Person(id)),
            ResearchEvidence::Event(id) => {
                for person in &self.people {
                    for (index, event) in person.profile.events.iter().enumerate() {
                        if event.research_ids.contains(&id) {
                            let key = if event.primary {
                                if !person.has_primary_event(event.kind) {
                                    continue;
                                }
                                EventKey::Primary(event.kind)
                            } else {
                                EventKey::Additional(index)
                            };
                            return Some(EvidenceTarget::Event(person.id, key));
                        }
                    }
                }
                self.relationship_events
                    .iter()
                    .enumerate()
                    .find_map(|(index, record)| {
                        record.event.research_ids.contains(&id).then(|| {
                            EvidenceTarget::Event(
                                record.participants[0],
                                EventKey::Relationship(index),
                            )
                        })
                    })
            }
            ResearchEvidence::Citation(id) => {
                let find = |(target, citations): (CitationTarget, &[Citation])| {
                    citations
                        .iter()
                        .position(|citation| citation.research_ids.contains(&id))
                        .map(|index| EvidenceTarget::Citation(target, index))
                };
                self.people
                    .iter()
                    .flat_map(profile_citation_lists)
                    .find_map(find)
                    .or_else(|| {
                        self.relationship_events
                            .iter()
                            .enumerate()
                            .find_map(|(index, record)| {
                                let target = CitationTarget::event(
                                    record.participants[0],
                                    EventKey::Relationship(index),
                                );
                                find((target, &record.event.citations))
                            })
                    })
            }
        }
    }

    pub fn research_citation_targets<'a>(
        &'a self,
        person: &'a Person,
    ) -> impl Iterator<Item = EvidenceTarget> + 'a {
        profile_citation_lists(person)
            .chain(
                self.relationship_events_for(person.id)
                    .map(|(index, record)| {
                        let target = CitationTarget::event(
                            record.participants[0],
                            EventKey::Relationship(index),
                        );
                        (target, record.event.citations.as_slice())
                    }),
            )
            .flat_map(|(target, citations)| {
                (0..citations.len()).map(move |index| EvidenceTarget::Citation(target, index))
            })
    }

    pub fn retain_available_research_evidence(&mut self) {
        let available: HashSet<_> = self
            .research_evidence_ids()
            .chain(
                self.people
                    .iter()
                    .map(|person| ResearchEvidence::Person(person.id)),
            )
            .collect();
        for task in self
            .people
            .iter_mut()
            .flat_map(|person| &mut person.profile.research)
        {
            task.update_evidence(|link| available.contains(&link).then_some(link));
        }
    }

    pub fn rekey_research_records(&mut self) -> Result<(), &'static str> {
        let mut keys = HashMap::new();
        for old in self.research_evidence_ids() {
            if let std::collections::hash_map::Entry::Vacant(entry) = keys.entry(old) {
                let new = new_evidence_id()?;
                entry.insert(match old {
                    ResearchEvidence::Event(_) => ResearchEvidence::Event(new),
                    ResearchEvidence::Citation(_) => ResearchEvidence::Citation(new),
                    ResearchEvidence::Person(_) => unreachable!(),
                });
            }
        }
        for person in &mut self.people {
            for event in &mut person.profile.events {
                rekey_ids(&mut event.research_ids, ResearchEvidence::Event, &keys);
            }
            for citation in person.all_citations_mut() {
                rekey_ids(
                    &mut citation.research_ids,
                    ResearchEvidence::Citation,
                    &keys,
                );
            }
            for task in &mut person.profile.research {
                task.update_evidence(|link| match link {
                    ResearchEvidence::Person(_) => Some(link),
                    _ => keys.get(&link).copied(),
                });
            }
        }
        for record in &mut self.relationship_events {
            rekey_ids(
                &mut record.event.research_ids,
                ResearchEvidence::Event,
                &keys,
            );
            for citation in &mut record.event.citations {
                rekey_ids(
                    &mut citation.research_ids,
                    ResearchEvidence::Citation,
                    &keys,
                );
            }
        }
        Ok(())
    }

    fn research_evidence_ids(&self) -> impl Iterator<Item = ResearchEvidence> {
        self.people
            .iter()
            .flat_map(|person| &person.profile.events)
            .chain(self.relationship_events.iter().map(|record| &record.event))
            .flat_map(|event| {
                event
                    .research_ids
                    .iter()
                    .copied()
                    .map(ResearchEvidence::Event)
            })
            .chain(self.all_citations().flat_map(|citation| {
                citation
                    .research_ids
                    .iter()
                    .copied()
                    .map(ResearchEvidence::Citation)
            }))
    }
}

fn profile_citation_lists(person: &Person) -> impl Iterator<Item = (CitationTarget, &[Citation])> {
    std::iter::once((
        CitationTarget::person(person.id),
        person.citations.as_slice(),
    ))
    .chain(
        person
            .profile
            .alternate_names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    CitationTarget::alternate_name(person.id, index),
                    name.citations.as_slice(),
                )
            }),
    )
    .chain(
        person
            .profile
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| !event.primary)
            .map(|(index, event)| {
                (
                    CitationTarget::event(person.id, EventKey::Additional(index)),
                    event.citations.as_slice(),
                )
            }),
    )
}

fn new_evidence_id() -> Result<u64, &'static str> {
    getrandom::u64().map_err(|_| "Could not create an evidence link. Try again.")
}

fn rekey_ids(
    ids: &mut [u64],
    wrap: impl Fn(u64) -> ResearchEvidence,
    keys: &HashMap<ResearchEvidence, ResearchEvidence>,
) {
    for id in ids {
        if let ResearchEvidence::Event(new) | ResearchEvidence::Citation(new) = keys[&wrap(*id)] {
            *id = new;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        branch_export::BranchExport,
        life::EventKind,
        research::{
            ResearchConclusion, ResearchSearch, ResearchStatus, ResearchTask, SearchOutcome,
        },
        tree_import::ImportConnection,
    };

    #[test]
    fn task_evidence_and_negative_search_survive_edits_and_reopening() {
        let mut family = Family::sample();
        let owner = family.people[0].id;
        let other = family.people[1].id;
        let first = family.people[0].profile.events.len();
        let first_key = EventKey::Additional(first);
        let second_key = EventKey::Additional(first + 1);
        let census = |date: &str| LifeEvent {
            kind: EventKind::Census,
            date: date.into(),
            ..LifeEvent::default()
        };
        family.people[0]
            .set_event(first_key, Some(census("1880")))
            .unwrap();
        family.people[0]
            .set_event(second_key, Some(census("1890")))
            .unwrap();
        let event = family
            .link_research_evidence(EvidenceTarget::Event(owner, second_key))
            .unwrap();
        let primary_key = EventKey::Primary(EventKind::Birth);
        let birth = family
            .link_research_evidence(EvidenceTarget::Event(owner, primary_key))
            .unwrap();
        let target = CitationTarget::person(owner);
        let index = family.people[0].citations.len();
        let citation = Citation {
            source: family.sources[0].id,
            locator: "Page 7".into(),
            ..Default::default()
        };
        family = family
            .with_citation(target, None, citation.clone(), None)
            .unwrap();
        let reference = family
            .link_research_evidence(EvidenceTarget::Citation(target, index))
            .unwrap();
        family.people[0]
            .save_research_task(ResearchTask {
                question: "Where was this family enumerated?".into(),
                status: ResearchStatus::Resolved,
                links: vec![ResearchEvidence::Person(other), event, birth, reference],
                searches: vec![ResearchSearch {
                    collection: "Parish census index".into(),
                    date_range: "1880–1889".into(),
                    outcome: SearchOutcome::NoResult,
                    notes: "Checked under both surnames.".into(),
                }],
                conclusion: Some(ResearchConclusion {
                    text: "The household first appears in the 1890 census.".into(),
                    evidence: vec![event, reference],
                }),
                ..ResearchTask::default()
            })
            .unwrap();

        family.people[0].set_event(first_key, None).unwrap();
        family.people[0]
            .set_event(first_key, Some(census("1891")))
            .unwrap();
        family = family
            .with_citation(
                target,
                Some(index),
                Citation {
                    locator: "Page 8".into(),
                    ..citation
                },
                None,
            )
            .unwrap();
        family = family.without_citation(target, 0).unwrap();

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("research.json");
        crate::storage::save_json(&family, &path, false).unwrap();
        let reopened = Family::load(&path).unwrap();
        let task = reopened.people[0].research_task(1).unwrap();
        assert_eq!(task, family.people[0].research_task(1).unwrap());
        assert_eq!(task.searches[0].outcome, SearchOutcome::NoResult);
        assert_eq!(
            reopened.resolve_research_evidence(event),
            Some(EvidenceTarget::Event(owner, first_key))
        );
        assert_eq!(
            reopened.resolve_research_evidence(birth),
            Some(EvidenceTarget::Event(owner, primary_key))
        );
        assert_eq!(
            reopened.resolve_research_evidence(reference),
            Some(EvidenceTarget::Citation(target, index - 1))
        );
        assert_eq!(
            reopened.citation_at(target, index - 1).unwrap().locator,
            "Page 8"
        );

        let branch = BranchExport::prepare(&reopened, HashSet::from([owner]), false).unwrap();
        let branch_task = branch.family.people[0].research_task(1).unwrap();
        assert_eq!(branch_task.links, [event, birth, reference]);
        assert_eq!(branch_task.conclusion, task.conclusion);

        let combined = reopened
            .preview_tree_import(&reopened, ImportConnection::Separate)
            .unwrap()
            .family;
        let imported = &combined.people[reopened.people.len()];
        let imported_other = combined.people[reopened.people.len() + 1].id;
        let imported_task = imported.research_task(1).unwrap();
        assert_eq!(
            imported_task.links[0],
            ResearchEvidence::Person(imported_other)
        );
        assert_ne!(imported_task.links[1], event);
        assert_eq!(
            combined.resolve_research_evidence(imported_task.links[1]),
            Some(EvidenceTarget::Event(imported.id, first_key))
        );
        assert_eq!(
            combined.resolve_research_evidence(imported_task.links[3]),
            Some(EvidenceTarget::Citation(
                CitationTarget::person(imported.id),
                index - 1
            ))
        );
    }

    #[test]
    fn legacy_research_task_opens_with_empty_evidence_fields() {
        let task: ResearchTask = serde_json::from_str(
            r#"{"id":1,"question":"Check the parish register","status":"resolved"}"#,
        )
        .unwrap();
        assert_eq!(task.status, ResearchStatus::Resolved);
        assert!(task.links.is_empty());
        assert!(task.searches.is_empty());
        assert!(task.conclusion.is_none());
    }
}
