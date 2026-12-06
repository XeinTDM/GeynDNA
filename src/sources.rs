use std::collections::{BTreeMap, BTreeSet};

use crate::{
    life::{EventKey, GalleryPhoto, LifeEvent, is_web_url},
    model::{Citation, CitationFact, CitationTarget, Family, PersonId, SourceRecord},
};

pub struct SourceUse {
    pub target: CitationTarget,
    pub index: usize,
    pub people: Vec<PersonId>,
    pub fact: String,
    pub locator: String,
}

pub type SourceUsage = BTreeMap<u64, Vec<SourceUse>>;

impl Citation {
    pub(crate) fn same_reference(&self, other: &Self) -> bool {
        self.source == other.source
            && self.scan_id == other.scan_id
            && self.scope == other.scope
            && self.locator == other.locator
            && self.record_url == other.record_url
            && self.transcription == other.transcription
            && self.note == other.note
            && self.quality == other.quality
    }

    pub fn web_link<'a>(
        &'a self,
        source: Option<&'a SourceRecord>,
    ) -> Option<(&'a str, &'static str)> {
        if is_web_url(&self.record_url) {
            Some((&self.record_url, "Open record website"))
        } else {
            source
                .filter(|source| is_web_url(&source.url))
                .map(|source| (source.url.as_str(), "Open source website"))
        }
    }

    pub(crate) fn validate_record_url(&self) -> Result<(), &'static str> {
        if self.record_url.is_empty() || is_web_url(&self.record_url) {
            Ok(())
        } else {
            Err("Enter a full record URL starting with https:// or http://.")
        }
    }
}

impl SourceRecord {
    pub fn same_record_as(&self, other: &Self) -> bool {
        self.title == other.title
            && self.author == other.author
            && self.publication == other.publication
            && self.url == other.url
            && self.text == other.text
    }
}

impl Family {
    pub fn citation_at(&self, target: CitationTarget, index: usize) -> Option<&Citation> {
        self.citation_list(target)?.get(index)
    }

    pub fn event_citations(
        &self,
        person: PersonId,
        key: EventKey,
    ) -> impl Iterator<Item = (usize, &Citation)> {
        let target = CitationTarget::event(person, key);
        self.citation_list(target)
            .into_iter()
            .flatten()
            .enumerate()
            .filter(move |(_, citation)| {
                !matches!(key, EventKey::Primary(_)) || target.fixed_scope() == Some(citation.scope)
            })
    }

    fn citation_list(&self, target: CitationTarget) -> Option<&[Citation]> {
        let person = self.get(target.person)?;
        let citations = match target.fact {
            CitationFact::AlternateName(name) => {
                &person.profile.alternate_names.get(name)?.citations
            }
            CitationFact::Event(EventKey::Additional(event)) => {
                &person
                    .profile
                    .events
                    .get(event)
                    .filter(|item| !item.primary)?
                    .citations
            }
            CitationFact::Event(EventKey::Relationship(event)) => {
                &self
                    .relationship_events
                    .get(event)
                    .filter(|record| record.participants.contains(&person.id))?
                    .event
                    .citations
            }
            _ => &person.citations,
        };
        Some(citations)
    }

    pub fn with_citations_for_people(
        &self,
        recipients: &BTreeSet<PersonId>,
        citation: Citation,
    ) -> Result<Self, &'static str> {
        citation.validate_record_url()?;
        if recipients.is_empty() {
            return Err("Select at least one person.");
        }
        if self.source(citation.source).is_none() {
            return Err("This source is no longer available.");
        }
        let mut candidate = self.clone();
        let mut found = 0;
        let mut added = false;
        for person in &mut candidate.people {
            if recipients.contains(&person.id) {
                found += 1;
                if !person
                    .citations
                    .iter()
                    .any(|existing| existing.same_reference(&citation))
                {
                    person.citations.push(citation.clone());
                    added = true;
                }
            }
        }
        if found != recipients.len() {
            return Err("One of the selected people is no longer available.");
        }
        if !added {
            return Err("Each selected person already has this citation.");
        }
        candidate.validate()?;
        Ok(candidate)
    }

    pub fn with_citations_for_events(
        &self,
        targets: &[CitationTarget],
        mut citation: Citation,
        source: Option<SourceRecord>,
    ) -> Result<Self, &'static str> {
        citation.validate_record_url()?;
        if targets.is_empty() {
            return Err("There are no events to cite.");
        }
        let mut candidate = self.clone();
        if let Some(source) = source {
            citation.source = candidate.update_source(source)?;
        }
        if candidate.source(citation.source).is_none() {
            return Err("This source is no longer available.");
        }
        let mut added = false;
        for &target in targets {
            let CitationFact::Event(key) = target.fact else {
                return Err("Choose a timeline event.");
            };
            let person = candidate
                .get(target.person)
                .ok_or("The selected person no longer exists.")?;
            if matches!(key, EventKey::Primary(kind) if !person.has_primary_event(kind)) {
                return Err("The timeline event is no longer available.");
            }
            citation.scope = target
                .fixed_scope()
                .ok_or("The timeline event is no longer available.")?;
            let citations = candidate.target_citations_mut(target)?;
            if !citations
                .iter()
                .any(|existing| existing.same_reference(&citation))
            {
                citations.push(citation.clone());
                added = true;
            }
        }
        if !added {
            return Err("Each selected event already has this citation.");
        }
        candidate.validate()?;
        Ok(candidate)
    }

    pub(crate) fn update_source(&mut self, mut source: SourceRecord) -> Result<u64, &'static str> {
        if source.title.trim().is_empty() {
            return Err("Enter a title for this source.");
        }
        if source.id == 0 {
            source.id = self
                .sources
                .iter()
                .map(|source| source.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("The tree has run out of source IDs.")?;
            let id = source.id;
            self.sources.push(source);
            Ok(id)
        } else {
            let id = source.id;
            let stored = self
                .sources
                .iter_mut()
                .find(|source| source.id == id)
                .ok_or("This source is no longer available.")?;
            source.documents = std::mem::take(&mut stored.documents);
            *stored = source;
            Ok(id)
        }
    }

    pub fn with_source_documents(
        &self,
        id: u64,
        update: impl FnOnce(&mut Vec<GalleryPhoto>) -> Result<(), &'static str>,
    ) -> Result<Self, &'static str> {
        let mut candidate = self.clone();
        let source = candidate
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or("This source is no longer available.")?;
        update(&mut source.documents)?;
        Ok(candidate)
    }

    pub fn with_source(&self, source: SourceRecord) -> Result<(Self, u64), &'static str> {
        let mut candidate = self.clone();
        let id = candidate.update_source(source)?;
        candidate.validate()?;
        Ok((candidate, id))
    }

    pub fn without_unused_source(&self, id: u64) -> Result<Self, &'static str> {
        if self.all_citations().any(|citation| citation.source == id) {
            return Err("This source still has citations.");
        }
        let mut candidate = self.clone();
        let index = candidate
            .sources
            .iter()
            .position(|source| source.id == id)
            .ok_or("This source is no longer available.")?;
        candidate.sources.remove(index);
        Ok(candidate)
    }

    pub fn combine_identical_sources(&self, keep: u64, other: u64) -> Result<Self, &'static str> {
        if keep == other {
            return Err("Choose two different source records.");
        }
        let left = self
            .source(keep)
            .ok_or("The source to keep is no longer available.")?;
        let right = self
            .source(other)
            .ok_or("The other source is no longer available.")?;
        if !left.same_record_as(right) {
            return Err("These records have different source details.");
        }
        let mut candidate = self.clone();
        let documents = right.documents.clone();
        let kept = candidate
            .sources
            .iter_mut()
            .find(|source| source.id == keep)
            .expect("validated source");
        for document in documents {
            if !kept.documents.iter().any(|existing| {
                existing == &document
                    || (!document.scan_id.is_empty() && existing.scan_id == document.scan_id)
            }) {
                kept.documents.push(document);
            }
        }
        let redirect = |citation: &mut Citation| {
            if citation.source == other {
                citation.source = keep;
            }
        };
        for person in &mut candidate.people {
            person.all_citations_mut().for_each(redirect);
        }
        for record in &mut candidate.relationship_events {
            record.event.citations.iter_mut().for_each(redirect);
        }
        candidate.sources.retain(|source| source.id != other);
        candidate.validate()?;
        Ok(candidate)
    }

    pub fn source_usage(&self) -> SourceUsage {
        let mut usage = SourceUsage::new();
        for person in &self.people {
            for (index, citation) in person.citations.iter().enumerate() {
                usage.entry(citation.source).or_default().push(SourceUse {
                    target: CitationTarget::person(person.id),
                    index,
                    people: vec![person.id],
                    fact: citation.scope.label().into(),
                    locator: citation.locator.clone(),
                });
            }
            for (name_index, name) in person.profile.alternate_names.iter().enumerate() {
                let fact = format!("{} · {}", name.label(), name.name);
                for (index, citation) in name.citations.iter().enumerate() {
                    usage.entry(citation.source).or_default().push(SourceUse {
                        target: CitationTarget::alternate_name(person.id, name_index),
                        index,
                        people: vec![person.id],
                        fact: fact.clone(),
                        locator: citation.locator.clone(),
                    });
                }
            }
            for (index, event) in person
                .profile
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| !event.primary)
            {
                record_event(
                    &mut usage,
                    CitationTarget::event(person.id, EventKey::Additional(index)),
                    &[person.id],
                    event,
                );
            }
        }
        for (index, record) in self.relationship_events.iter().enumerate() {
            let Some(&first) = record.participants.first() else {
                continue;
            };
            record_event(
                &mut usage,
                CitationTarget::event(first, EventKey::Relationship(index)),
                &record.participants,
                &record.event,
            );
        }
        usage
    }
}

fn record_event(
    usage: &mut SourceUsage,
    target: CitationTarget,
    participants: &[PersonId],
    event: &LifeEvent,
) {
    for (index, citation) in event.citations.iter().enumerate() {
        let fact = if event.date.is_empty() {
            event.name().to_owned()
        } else {
            format!("{} · {}", event.name(), event.date)
        };
        usage.entry(citation.source).or_default().push(SourceUse {
            target,
            index,
            people: participants.to_vec(),
            fact,
            locator: citation.locator.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_links_prefer_the_exact_record_and_validate_edits() {
        let family = Family::sample();
        let mut source = family.sources[0].clone();
        source.url = "https://example.test/collection".into();
        let mut citation = Citation {
            source: source.id,
            ..Default::default()
        };
        assert_eq!(
            citation.web_link(Some(&source)),
            Some((source.url.as_str(), "Open source website"))
        );

        citation.record_url = "https://example.test/record/17".into();
        assert_eq!(
            citation.web_link(Some(&source)),
            Some((citation.record_url.as_str(), "Open record website"))
        );
        let target = CitationTarget::person(1);
        let edited = family
            .with_citation(target, None, citation.clone(), None)
            .unwrap();
        assert_eq!(edited.people[0].citations.last(), Some(&citation));

        citation.record_url = "file:///private.txt".into();
        assert!(
            family
                .with_citation(target, None, citation.clone(), None)
                .is_err()
        );
        assert!(
            family
                .with_citations_for_people(&BTreeSet::from([1]), citation.clone())
                .is_err()
        );
        assert_eq!(
            citation.web_link(Some(&source)),
            Some((source.url.as_str(), "Open source website"))
        );
    }
    use crate::{
        life::{EventKind, RelationshipEvent},
        model::{CitationScope, Person},
    };

    #[test]
    fn one_source_can_add_independent_citations_to_many_people() {
        let family = Family::sample();
        let citation = Citation {
            source: family.sources[0].id,
            scope: CitationScope::Residence,
            locator: "Page 12, household 3".into(),
            transcription: "Recorded together".into(),
            quality: Some(3),
            ..Citation::default()
        };
        let first = family
            .with_citations_for_people(&BTreeSet::from([1]), citation.clone())
            .unwrap();
        assert!(
            first
                .with_citations_for_people(&BTreeSet::from([1, 900]), citation.clone())
                .is_err()
        );
        let batch = first
            .with_citations_for_people(&BTreeSet::from([1, 2]), citation.clone())
            .unwrap();
        let counts = |tree: &Family| {
            (1..=3)
                .map(|id| {
                    tree.get(id)
                        .unwrap()
                        .citations
                        .iter()
                        .filter(|item| **item == citation)
                        .count()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(counts(&family), [0, 0, 0]);
        assert_eq!(counts(&first), [1, 0, 0]);
        assert_eq!(counts(&batch), [1, 1, 0]);
        assert!(
            batch
                .with_citations_for_people(&BTreeSet::from([1, 2]), citation.clone())
                .is_err()
        );
        let edited = batch
            .without_citation(
                CitationTarget::person(1),
                batch.get(1).unwrap().citations.len() - 1,
            )
            .unwrap();
        assert_eq!(counts(&edited), [0, 1, 0]);
    }

    #[test]
    fn event_citations_keep_original_indices_and_exclude_other_scopes() {
        let mut family = Family::sample();
        family.people[0].citations.insert(
            0,
            Citation {
                source: 1,
                locator: "General evidence".into(),
                ..Default::default()
            },
        );
        let birth = EventKey::Primary(EventKind::Birth);
        let entries = family.event_citations(1, birth).collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        let (index, citation) = entries[0];
        assert_eq!(index, 1);
        assert_eq!(
            family.citation_at(CitationTarget::event(1, birth), index),
            Some(citation)
        );
        assert!(
            family
                .event_citations(1, EventKey::Primary(EventKind::Death))
                .next()
                .is_none()
        );
    }

    #[test]
    fn library_tracks_exact_uses_and_preserves_citations_when_records_change() {
        let mut family = Family {
            people: vec![
                Person {
                    id: 1,
                    name: "Ann Ward".into(),
                    ..Person::default()
                },
                Person {
                    id: 2,
                    name: "James Ward".into(),
                    ..Person::default()
                },
            ],
            relationship_events: vec![RelationshipEvent {
                participants: vec![1, 2],
                event: LifeEvent {
                    kind: EventKind::Marriage,
                    date: "1852".into(),
                    ..LifeEvent::default()
                },
            }],
            ..Family::default()
        };
        family.people[0].profile.events.push(LifeEvent {
            kind: EventKind::Census,
            date: "1860".into(),
            ..LifeEvent::default()
        });
        let source = SourceRecord {
            title: "Ward family records".into(),
            ..SourceRecord::default()
        };
        let (family, keep) = family.with_source(source.clone()).unwrap();
        let (mut family, other) = family.with_source(source).unwrap();
        let targets = [
            (
                CitationTarget::event(1, EventKey::Primary(EventKind::Birth)),
                keep,
                "Birth entry",
            ),
            (
                CitationTarget::event(1, EventKey::Additional(0)),
                other,
                "Census page 8",
            ),
            (
                CitationTarget::event(2, EventKey::Relationship(0)),
                other,
                "Marriage register",
            ),
        ];
        for (target, source, locator) in targets {
            family = family
                .with_citation(
                    target,
                    None,
                    Citation {
                        source,
                        locator: locator.into(),
                        note: format!("Notes for {locator}"),
                        ..Citation::default()
                    },
                    None,
                )
                .unwrap();
        }

        let usage = family.source_usage();
        for (&source, uses) in &usage {
            for record in uses {
                let citation = family.citation_at(record.target, record.index).unwrap();
                assert_eq!(citation.source, source);
                assert_eq!(citation.locator, record.locator);
            }
        }
        assert_eq!(usage[&keep][0].fact, CitationScope::Birth.label());
        assert_eq!(usage[&other].len(), 2);
        assert!(family.without_unused_source(other).is_err());
        let shared = &usage[&other][1];
        assert_eq!(
            shared.target.fact,
            crate::model::CitationFact::Event(EventKey::Relationship(0))
        );
        assert_eq!(shared.people, [1, 2]);
        assert_eq!(shared.fact, "Marriage · 1852");
        assert_eq!(shared.locator, "Marriage register");

        let combined = family.combine_identical_sources(keep, other).unwrap();
        let mut edited = combined.source(keep).unwrap().clone();
        edited.publication = "County archive".into();
        let (updated, id) = combined.with_source(edited.clone()).unwrap();
        assert_eq!(id, keep);
        assert_eq!(updated.source(keep), Some(&edited));
        assert!(updated.source(other).is_none());
        assert_eq!(updated.source_usage()[&keep].len(), 3);
        assert!(updated.all_citations().all(|citation| {
            citation.source == keep && citation.note == format!("Notes for {}", citation.locator)
        }));
        let detached = updated
            .without_citation(shared.target, shared.index)
            .unwrap();
        assert_eq!(detached.source_usage()[&keep].len(), 2);
    }

    #[test]
    fn only_unused_sources_can_be_removed_and_duplicate_titles_remain_distinct() {
        let family = Family::default();
        assert!(family.with_source(SourceRecord::default()).is_err());
        let (family, first) = family
            .with_source(SourceRecord {
                title: "County register".into(),
                publication: "Northern county".into(),
                ..SourceRecord::default()
            })
            .unwrap();
        let (family, second) = family
            .with_source(SourceRecord {
                title: "County register".into(),
                publication: "Southern county".into(),
                ..SourceRecord::default()
            })
            .unwrap();
        assert!(family.combine_identical_sources(first, second).is_err());
        let updated = family.without_unused_source(second).unwrap();
        assert!(updated.source(first).is_some());
        assert!(updated.source(second).is_none());
    }

    #[test]
    fn source_edits_preserve_documents_and_combining_keeps_both_collections() {
        use crate::life::GalleryPhoto;

        let mut family = Family::sample();
        let first = GalleryPhoto {
            scan_id: String::new(),
            title: "Page one".into(),
            image: family.people[0].portrait.clone().unwrap(),
            details: Default::default(),
        };
        let second = GalleryPhoto {
            scan_id: String::new(),
            title: "Page two".into(),
            image: family.people[1].portrait.clone().unwrap(),
            details: Default::default(),
        };
        family.sources[0].documents = vec![first.clone()];
        let title = family.sources[0].title.clone();
        let (edited, _) = family
            .with_source(SourceRecord {
                id: 1,
                title: title.clone(),
                author: "Archive staff".into(),
                ..SourceRecord::default()
            })
            .unwrap();
        let duplicate = SourceRecord {
            id: 0,
            documents: vec![first.clone(), second.clone()],
            ..edited.sources[0].clone()
        };
        let (candidate, other_id) = edited.with_source(duplicate).unwrap();
        let combined = candidate.combine_identical_sources(1, other_id).unwrap();
        assert_eq!(combined.sources[0].documents, [first, second]);
        assert!(combined.source(other_id).is_none());
    }
}
