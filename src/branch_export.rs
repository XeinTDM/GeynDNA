use std::collections::HashSet;

use crate::model::{Family, PersonId};

pub struct BranchExport {
    pub family: Family,
    pub partial_relationship_events: usize,
    pub pictures: usize,
}

impl BranchExport {
    pub fn prepare(
        original: &Family,
        mut included: HashSet<PersonId>,
        include_partners: bool,
    ) -> Result<Self, &'static str> {
        if include_partners {
            let partners = original.partnerships.iter().filter_map(|&[left, right]| {
                match (included.contains(&left), included.contains(&right)) {
                    (true, false) => Some(right),
                    (false, true) => Some(left),
                    _ => None,
                }
            });
            let co_parents = original
                .people
                .iter()
                .filter(|person| {
                    included.contains(&person.id)
                        && person
                            .parents
                            .iter()
                            .any(|parent| included.contains(parent))
                })
                .flat_map(|person| person.parents.iter().copied());
            let extra: Vec<_> = partners.chain(co_parents).collect();
            included.extend(extra);
        }

        let people: Vec<_> = original
            .people
            .iter()
            .filter(|person| included.contains(&person.id))
            .cloned()
            .map(|mut person| {
                person.parents.retain(|id| included.contains(id));
                person.parent_types.retain(|id, _| included.contains(id));
                person
            })
            .collect();
        if people.is_empty() {
            return Err("This branch has no people to export.");
        }

        let mut partial_relationship_events = 0;
        let relationship_events: Vec<_> = original
            .relationship_events
            .iter()
            .filter(|record| record.participants.iter().any(|id| included.contains(id)))
            .map(|record| {
                let mut record = record.clone();
                let previous = record.participants.len();
                record.participants.retain(|id| included.contains(id));
                partial_relationship_events += usize::from(record.participants.len() != previous);
                record
            })
            .collect();
        let mut family = Family {
            person_id_floor: 0,
            people,
            partnerships: original
                .partnerships
                .iter()
                .copied()
                .filter(|ids| ids.iter().all(|id| included.contains(id)))
                .collect(),
            relationship_events,
            historical_places: Default::default(),
            sources: Vec::new(),
            review_dismissals: original
                .review_dismissals
                .iter()
                .filter(|key| {
                    included.contains(&key.person)
                        && key.related.is_none_or(|id| included.contains(&id))
                })
                .cloned()
                .collect(),
        };
        let cited: HashSet<_> = family
            .all_citations()
            .map(|citation| citation.source)
            .collect();
        family.sources.extend(
            original
                .sources
                .iter()
                .filter(|source| cited.contains(&source.id))
                .cloned(),
        );
        let referenced = family.place_references().collect::<HashSet<_>>();
        family.historical_places.extend(
            original
                .historical_places
                .iter()
                .filter(|(id, _)| referenced.contains(id))
                .map(|(&id, place)| (id, place.clone())),
        );
        family.retain_available_research_evidence();
        family.validate()?;
        let pictures = family
            .people
            .iter()
            .map(|person| usize::from(person.portrait.is_some()) + person.profile.photos.len())
            .sum::<usize>()
            + family
                .sources
                .iter()
                .map(|source| source.documents.len())
                .sum::<usize>();
        Ok(Self {
            family,
            partial_relationship_events,
            pictures,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        life::{EventKind, GalleryPhoto, LifeEvent, RelationshipEvent},
        model::{Citation, CitationScope, SourceRecord},
        relationships::ParentKind,
    };

    #[test]
    fn branch_keeps_evidence_and_resolves_links_at_its_boundary() {
        let mut family = Family::sample();
        family.people[2].set_parent_kind(1, ParentKind::Adoptive);
        let image = family.people[0].portrait.clone().unwrap();
        family.sources.extend([
            SourceRecord {
                id: 21,
                title: "Marriage register".into(),
                documents: vec![GalleryPhoto {
                    scan_id: String::new(),
                    title: "Page 7".into(),
                    image,
                    details: Default::default(),
                }],
                ..Default::default()
            },
            SourceRecord {
                id: 92,
                title: "Outside the branch".into(),
                ..Default::default()
            },
        ]);
        family.people[4].citations = vec![Citation {
            source: 92,
            scope: CitationScope::Birth,
            ..Default::default()
        }];
        family.relationship_events.push(RelationshipEvent {
            participants: vec![3, 4],
            event: LifeEvent {
                kind: EventKind::Marriage,
                date: "1985".into(),
                citations: vec![Citation {
                    source: 21,
                    locator: "Page 7".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        });
        let direct = BranchExport::prepare(&family, family.ancestors(3), false).unwrap();
        assert_eq!(
            direct
                .family
                .people
                .iter()
                .map(|person| person.id)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(
            direct.family.get(3).unwrap().parent_kind(1),
            ParentKind::Adoptive
        );
        assert_eq!(direct.family.relationship_events[0].participants, [3]);
        assert_eq!(direct.partial_relationship_events, 1);
        assert_eq!(
            direct.family.relationship_events[0].event.citations[0].source,
            21
        );
        assert_eq!(
            direct
                .family
                .sources
                .iter()
                .map(|source| source.id)
                .collect::<Vec<_>>(),
            [1, 21]
        );
        assert_eq!(direct.pictures, 4);

        let with_partners = BranchExport::prepare(&family, family.ancestors(3), true).unwrap();
        assert_eq!(
            with_partners.family.relationship_events[0].participants,
            [3, 4]
        );
        assert!(with_partners.family.partnerships.contains(&[3, 4]));
        assert_eq!(with_partners.partial_relationship_events, 0);

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("branch.gdz");
        crate::gedzip::write(&direct.family, &path).unwrap();
        let read = crate::gedzip::read(&path).unwrap().family;
        assert_eq!(read.people.len(), 3);
        let event = &read.relationship_events[0];
        assert_eq!(event.participants.len(), 1);
        assert_eq!(event.event.citations[0].locator, "Page 7");
        assert_eq!(
            read.source(event.event.citations[0].source)
                .unwrap()
                .documents[0]
                .title,
            "Page 7"
        );
    }
}
