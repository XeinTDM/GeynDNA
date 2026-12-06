use std::collections::BTreeSet;

use crate::{
    life::{EventKey, EventKind, LifeEvent, RelationshipEvent},
    model::{Citation, CitationScope, Family, Person, PersonId, SourceRecord},
};

pub(crate) struct CensusRecord {
    pub event: LifeEvent,
    pub people: BTreeSet<PersonId>,
    pub new_people: Vec<String>,
}

pub(crate) struct CensusEvidence {
    pub source: SourceRecord,
    pub citation: Citation,
}

impl Family {
    pub(crate) fn with_census_record(
        &self,
        existing: Option<(PersonId, usize)>,
        draft: CensusRecord,
        evidence: Option<CensusEvidence>,
    ) -> Result<Self, &'static str> {
        let CensusRecord {
            mut event,
            people,
            new_people,
        } = draft;
        if crate::life::impossible_calendar_date(&event.date) {
            return Err("Check the census date. The recorded day or month is invalid.");
        }
        if people.iter().any(|&person| self.get(person).is_none()) {
            return Err("A selected person is no longer in the tree.");
        }
        let mut candidate = self.clone();
        let mut participants: Vec<_> = people.into_iter().collect();
        let mut last_id = self.person_id_high_watermark();
        for name in new_people {
            if name.trim().is_empty() {
                return Err("Enter a name for each new profile.");
            }
            last_id = last_id
                .checked_add(1)
                .ok_or("The tree has run out of person IDs.")?;
            candidate.people.push(Person {
                id: last_id,
                name,
                ..Default::default()
            });
            participants.push(last_id);
        }
        if participants.is_empty() {
            return Err("Match at least one person to the census.");
        }
        event.kind = EventKind::Census;
        event.primary = false;
        event.citations.clear();
        if let Some((person, index)) = existing {
            let record = candidate
                .relationship_events
                .get_mut(index)
                .filter(|record| {
                    record.event.kind == EventKind::Census && record.participants.contains(&person)
                })
                .ok_or("This household census is no longer available.")?;
            event.research_ids = std::mem::take(&mut record.event.research_ids);
            event.citations = std::mem::take(&mut record.event.citations);
        }
        if event.citations.is_empty()
            && let Some(CensusEvidence {
                source,
                mut citation,
            }) = evidence
        {
            citation.validate_record_url()?;
            citation.source = candidate.update_source(source)?;
            citation.scope = CitationScope::General;
            event.citations.push(citation);
        }
        if event.is_empty() {
            return Err("Enter a census date, place, note, or source.");
        }
        let record = RelationshipEvent {
            participants,
            event,
        };
        if let Some((_, index)) = existing {
            candidate.relationship_events[index] = record;
        } else {
            candidate.relationship_events.push(record);
        }
        candidate.validate()?;
        Ok(candidate)
    }

    pub(crate) fn shared_census(
        &self,
        person: PersonId,
        key: EventKey,
    ) -> Option<&RelationshipEvent> {
        let EventKey::Relationship(index) = key else {
            return None;
        };
        self.relationship_event(person, index)
            .filter(|record| record.event.kind == EventKind::Census)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::GalleryPhoto,
        photo::{PhotoRotation, Portrait},
    };

    #[test]
    fn an_undated_census_can_preserve_a_source_reference() {
        let family = Family::sample();
        let draft = || CensusRecord {
            event: LifeEvent::default(),
            people: BTreeSet::from([1]),
            new_people: Vec::new(),
        };
        assert!(family.with_census_record(None, draft(), None).is_err());
        let saved = family
            .with_census_record(
                None,
                draft(),
                Some(CensusEvidence {
                    source: SourceRecord {
                        title: "Unidentified census".into(),
                        ..Default::default()
                    },
                    citation: Citation {
                        locator: "Sheet 9".into(),
                        ..Default::default()
                    },
                }),
            )
            .unwrap();
        assert_eq!(
            saved.relationship_events[0].event.citations[0].locator,
            "Sheet 9"
        );
    }

    #[test]
    fn shared_census_edits_and_archives_preserve_members_citations_and_original_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sheet.png");
        image::RgbImage::from_pixel(120, 80, image::Rgb([53, 66, 75]))
            .save(&path)
            .unwrap();
        let original = std::fs::read(&path).unwrap();
        let family = Family::sample();
        let draft = |place: &str, new_people| CensusRecord {
            event: LifeEvent {
                kind: EventKind::Census,
                date: "1961".into(),
                place: place.into(),
                ..Default::default()
            },
            people: BTreeSet::from([1, 2, 3]),
            new_people,
        };
        let mut photo = GalleryPhoto {
            scan_id: String::new(),
            title: "Census sheet".into(),
            image: Portrait::from_scan_file(&path).unwrap(),
            details: Default::default(),
        };
        photo.details.rotation = PhotoRotation::Right;
        let created = family
            .with_census_record(
                None,
                draft("7 Garden Street", vec!["New household member".into()]),
                Some(CensusEvidence {
                    source: SourceRecord {
                        title: "1961 Census".into(),
                        documents: vec![photo],
                        ..Default::default()
                    },
                    citation: Citation {
                        locator: "Page 7".into(),
                        transcription: "Original household listing".into(),
                        ..Default::default()
                    },
                }),
            )
            .unwrap();
        assert_eq!(created.relationship_events.len(), 1);
        assert_eq!(created.relationship_events[0].participants, [1, 2, 3, 9]);
        assert_eq!(created.partnerships, family.partnerships);
        assert_eq!(created.get(9).unwrap().name, "New household member");
        let mut changes = draft("9 Garden Street", Vec::new());
        changes.people.insert(9);
        let edited = created
            .with_census_record(Some((3, 0)), changes, None)
            .unwrap();
        for id in [1, 2, 3, 9] {
            let person = edited.get(id).unwrap();
            assert!(person.profile.events.is_empty());
            let event = edited
                .profile_event(person, EventKey::Relationship(0))
                .unwrap();
            assert_eq!(event.place, "9 Garden Street");
            assert_eq!(event.citations[0].locator, "Page 7");
        }
        let backup =
            serde_json::from_slice::<Family>(&serde_json::to_vec(&edited).unwrap()).unwrap();
        let archive = directory.path().join("census.gdz");
        crate::gedzip::write(&edited, &archive).unwrap();
        let imported = crate::gedzip::read(&archive).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        for restored in [backup, imported.family] {
            assert_eq!(restored.relationship_events, edited.relationship_events);
            assert_eq!(restored.partnerships, edited.partnerships);
            let scan = &restored.sources.last().unwrap().documents[0];
            assert_eq!(scan.image.original(), Some(original.as_slice()));
            assert_eq!(scan.details.rotation, PhotoRotation::Right);
        }
    }
}
