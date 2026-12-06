use crate::{
    life::{EventKey, EventKind, LifeEvent, event_span, impossible_calendar_date},
    model::{Citation, CitationTarget, Family, PersonId},
};

pub(crate) struct MarriageRecord {
    pub spouses: [PersonId; 2],
    pub date: String,
    pub place: String,
    pub residences: [String; 2],
    pub locator: String,
}

pub(crate) struct MarriageReview {
    pub spouses: [PersonId; 2],
    pub locator: String,
    pub facts: Vec<ReviewedFact>,
}

pub(crate) struct ReviewedFact {
    pub people: Vec<PersonId>,
    pub recorded: LifeEvent,
    pub comparisons: Vec<LifeEvent>,
    pub action: FactAction,
    pub include: bool,
}

pub(crate) enum FactAction {
    Cite(EventKey),
    Add,
    Alternate,
}

impl ReviewedFact {
    fn new(
        people: Vec<PersonId>,
        recorded: LifeEvent,
        existing: Vec<(Option<EventKey>, LifeEvent)>,
    ) -> Self {
        let matching = existing.iter().find_map(|(key, event)| {
            (*key).filter(|_| event.date == recorded.date && event.place == recorded.place)
        });
        let action = match matching {
            Some(key) => FactAction::Cite(key),
            None if existing.is_empty() => FactAction::Add,
            None => FactAction::Alternate,
        };
        Self {
            people,
            recorded,
            comparisons: existing.into_iter().map(|(_, event)| event).collect(),
            action,
            include: true,
        }
    }
}

impl Family {
    pub(crate) fn review_marriage_record(
        &self,
        record: MarriageRecord,
    ) -> Result<MarriageReview, &'static str> {
        let MarriageRecord {
            spouses,
            date,
            place,
            residences,
            locator,
        } = record;
        if spouses[0] == spouses[1] {
            return Err("Choose a different profile for each spouse.");
        }
        let [first, second] = spouses;
        let first = self.get(first).ok_or("The first spouse is unavailable.")?;
        let second = self
            .get(second)
            .ok_or("The second spouse is unavailable.")?;
        if date.is_empty() && place.is_empty() && residences.iter().all(String::is_empty) {
            return Err("Enter a marriage date, marriage place, or residence.");
        }
        if impossible_calendar_date(&date) {
            return Err("Check the marriage date. The recorded day or month is invalid.");
        }

        let mut pair = spouses;
        pair.sort_unstable();
        let mut marriages = self
            .relationship_events_for(first.id)
            .filter(|(_, shared)| {
                shared.event.kind == EventKind::Marriage && shared.participants.as_slice() == pair
            })
            .map(|(index, shared)| (Some(EventKey::Relationship(index)), shared.event.clone()))
            .collect::<Vec<_>>();
        for person in [first, second] {
            // A marriage without an identified partner could concern a different spouse.
            marriages.extend(
                self.profile_timeline(person)
                    .into_iter()
                    .filter(|(key, event)| {
                        event.kind == EventKind::Marriage
                            && match *key {
                                EventKey::Relationship(index) => self
                                    .relationship_event(person.id, index)
                                    .is_some_and(|shared| shared.participants.len() == 1),
                                _ => true,
                            }
                    })
                    .map(|(_, mut event)| {
                        event.title = format!("{} · partner unspecified", person.name);
                        (None, event)
                    }),
            );
        }
        let mut facts = vec![ReviewedFact::new(
            spouses.to_vec(),
            LifeEvent {
                kind: EventKind::Marriage,
                date: date.clone(),
                place,
                ..Default::default()
            },
            marriages,
        )];
        for (person, place) in [first, second].into_iter().zip(residences) {
            if place.is_empty() {
                continue;
            }
            let existing = person
                .timeline()
                .into_iter()
                .filter(|(_, event)| {
                    event.kind == EventKind::Residence
                        && match (event_span(&date), event_span(&event.date)) {
                            (Some((start, end)), Some((old_start, old_end))) => {
                                start <= old_end && old_start <= end
                            }
                            _ => true,
                        }
                })
                .map(|(key, event)| (Some(key), event))
                .collect();
            facts.push(ReviewedFact::new(
                vec![person.id],
                LifeEvent {
                    kind: EventKind::Residence,
                    date: date.clone(),
                    place,
                    ..Default::default()
                },
                existing,
            ));
        }
        Ok(MarriageReview {
            spouses,
            locator,
            facts,
        })
    }

    pub(crate) fn with_marriage_record(
        &self,
        source_id: u64,
        scan_index: usize,
        review: &MarriageReview,
    ) -> Result<Self, String> {
        if !review.facts.iter().any(|fact| fact.include) {
            return Err("Select at least one fact to save.".into());
        }
        let mut family = self.clone();
        let scan = family
            .sources
            .iter_mut()
            .find(|source| source.id == source_id)
            .and_then(|source| source.documents.get_mut(scan_index))
            .ok_or("This scan is no longer available.")?;
        if scan.scan_id.is_empty() {
            let mut id = [0; 16];
            getrandom::fill(&mut id).map_err(|error| error.to_string())?;
            scan.scan_id = format!("{:032x}", u128::from_be_bytes(id));
        }
        let scan_id = scan.scan_id.clone();
        for fact in review.facts.iter().filter(|fact| fact.include) {
            let person = fact.people[0];
            let mut event = fact.recorded.clone();
            let key = match fact.action {
                FactAction::Cite(key) => key,
                FactAction::Add | FactAction::Alternate => {
                    if matches!(fact.action, FactAction::Alternate) {
                        event.title = format!("{} (alternate)", event.kind.label());
                    }
                    if event.kind == EventKind::Marriage {
                        let index = family.relationship_events.len();
                        family = family.with_relationship_event(
                            person,
                            None,
                            Some(review.spouses[1]),
                            Some(event),
                        )?;
                        EventKey::Relationship(index)
                    } else {
                        let profile = family
                            .people
                            .iter_mut()
                            .find(|profile| profile.id == person)
                            .ok_or("A spouse is no longer in the tree.")?;
                        let key = if !profile.has_primary_event(EventKind::Residence)
                            && matches!(fact.action, FactAction::Add)
                        {
                            EventKey::Primary(EventKind::Residence)
                        } else {
                            EventKey::Additional(profile.profile.events.len())
                        };
                        profile.set_event(key, Some(event))?;
                        key
                    }
                }
            };
            let target = CitationTarget::event(person, key);
            let citation = Citation {
                source: source_id,
                scan_id: scan_id.clone(),
                locator: review.locator.clone(),
                scope: target.fixed_scope().ok_or("This fact cannot be cited.")?,
                ..Default::default()
            };
            let citations = family.target_citations_mut(target)?;
            if !citations.iter().any(|existing| {
                existing.source == citation.source
                    && existing.scan_id == citation.scan_id
                    && existing.locator == citation.locator
                    && existing.scope == citation.scope
            }) {
                citations.push(citation);
            }
        }
        family.validate()?;
        Ok(family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::life::GalleryPhoto;

    fn register() -> Family {
        let mut family = Family::sample();
        let image = family.people[0].portrait.clone().unwrap();
        family.sources[0].documents = ["Page 16", "Page 17"]
            .map(|title| GalleryPhoto {
                scan_id: String::new(),
                title: title.into(),
                image: image.clone(),
                details: Default::default(),
            })
            .into();
        family
    }

    fn record() -> MarriageRecord {
        MarriageRecord {
            spouses: [2, 1],
            date: "11 May 1954".into(),
            place: "York".into(),
            residences: ["12 Bridge Street".into(), "8 Station Road".into()],
            locator: "Page 17, entry 24".into(),
        }
    }

    #[test]
    fn preserves_existing_facts_and_reuses_matches_without_duplicate_citations() {
        let existing = LifeEvent {
            kind: EventKind::Marriage,
            date: "12 May 1954".into(),
            place: "Leeds".into(),
            ..Default::default()
        };
        let family = register()
            .with_relationship_event(1, None, Some(2), Some(existing.clone()))
            .unwrap();
        let review = family.review_marriage_record(record()).unwrap();
        assert!(matches!(review.facts[0].action, FactAction::Alternate));
        assert_eq!(review.facts[0].comparisons, [existing.clone()]);
        let saved = family.with_marriage_record(1, 1, &review).unwrap();
        assert_eq!(saved.relationship_events[0].event, existing);
        assert_eq!(saved.relationship_events[1].participants, [1, 2]);
        let marriage = &saved.relationship_events[1].event;
        assert_eq!(marriage.name(), "Marriage (alternate)");

        for (person, place) in [(2, "12 Bridge Street"), (1, "8 Station Road")] {
            assert_eq!(
                saved.get(person).unwrap().details.residence,
                "York, England"
            );
            let (_, event) = saved
                .get(person)
                .unwrap()
                .timeline()
                .into_iter()
                .find(|(_, event)| event.place == place)
                .unwrap();
            assert_eq!(event.citations, marriage.citations);
        }
        let repeated = saved.review_marriage_record(record()).unwrap();
        assert!(
            repeated
                .facts
                .iter()
                .all(|fact| matches!(fact.action, FactAction::Cite(_)))
        );
        assert_eq!(saved.with_marriage_record(1, 1, &repeated).unwrap(), saved);
    }

    #[test]
    fn skips_unapproved_facts_and_retains_the_exact_scan_across_exports_and_reordering() {
        let family = register();
        let mut review = family.review_marriage_record(record()).unwrap();
        review.facts[1].include = false;
        let saved = family.with_marriage_record(1, 1, &review).unwrap();
        assert_eq!(saved.get(2).unwrap(), family.get(2).unwrap());
        assert!(!saved.sources[0].documents[1].scan_id.is_empty());
        let citation = &saved.relationship_events[0].event.citations[0];
        assert_eq!(citation.locator, "Page 17, entry 24");
        assert_eq!(saved.sources[0].citation_scan(citation), Some(1));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("marriage.gdz");
        crate::gedzip::write(&saved, &path).unwrap();
        let imported = crate::gedzip::read(&path).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let mut source = imported.family.sources[0].clone();
        let imported_citation = &imported.family.relationship_events[0].event.citations[0];
        assert_eq!(source.citation_scan(imported_citation), Some(1));
        source.documents.remove(0);
        source.documents[0].title = "Renamed page".into();
        assert_eq!(source.citation_scan(imported_citation), Some(0));
        source.documents[0] = saved.sources[0].documents[0].clone();
        assert_eq!(source.citation_scan(imported_citation), None);
    }
}
